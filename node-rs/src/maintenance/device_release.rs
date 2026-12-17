//! Root-only migration and recovery for the existing A/B/C device services.
//!
//! This executable stages only the already approved device policy, writes a
//! short-lived service override, and verifies the resulting local state. The
//! per-device private keys remain owned by their existing service accounts.
use super::*;
use base64::Engine;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, IsTerminal, Read, Write},
    net::{Ipv4Addr, TcpListener},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio as SyncStdio,
    time::Duration,
};
use tokio::{process::Command, time::sleep};

const RELEASE: &str = "/opt/clusterpilot-releases/20261216-r13-device-rust";
const LISTENER_RELEASE: &str = "/opt/clusterpilot-releases/20261216-r14-listener-rust";
const R1: &str = "/opt/clusterpilot-releases/20261213-r1";
const R4: &str = "/opt/clusterpilot-releases/20261213-r4";
const R6: &str = "/opt/clusterpilot-releases/20261213-r6";
const SYSTEM: &str = "/etc/systemd/system";
const FEED: &str = "/var/lib/clusterpilot-device-feed";
const ROOT: &str = "/var/lib/clusterpilot-device-authority";
const NETWORK: &str = "clusterpilot-server-reads-v1";
const PORT: u16 = 17416;
const TARGET: u16 = 7411;
const SIGNER: &str = "cp-device-signer";
const PEER: &str = "clusterpilot-peer";
const LABEL: &str = "98-clusterpilot-devices.conf";
const LISTENER_LABEL: &str = "99-clusterpilot-listener.conf";
const RENEW: &str = "clusterpilot-device-renew";
const TIMER_PREFIX: &str = "clusterpilot-restore-devices-";
const DROPIN: &str = "[Service]\nExecStart=\nExecStart=";
const MAX_FILE: u64 = 1 << 20;
const MAX_CHILD_OUTPUT: usize = 1 << 20;
const WEEK: i64 = 604800;

#[derive(Clone, Copy)]
struct Node {
    id: &'static str,
    unit: &'static str,
    settings: &'static str,
    account: &'static str,
}

const NODES: [Node; 3] = [
    Node {
        id: "A",
        unit: "clusterpilot-controller",
        settings: "/etc/clusterpilot/controller/settings.json",
        account: "cp-controller",
    },
    Node {
        id: "B",
        unit: "clusterpilot-node",
        settings: "/etc/clusterpilot/node/settings.json",
        account: "cp-node",
    },
    Node {
        id: "C",
        unit: "clusterpilot-member-node",
        settings: "/etc/clusterpilot-member/settings.json",
        account: "cp-member-node",
    },
];

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "review device release state")
}

fn require(valid: bool) -> io::Result<()> {
    if valid { Ok(()) } else { Err(invalid()) }
}

fn node(id: &str) -> io::Result<Node> {
    NODES
        .iter()
        .copied()
        .find(|n| n.id == id)
        .ok_or_else(invalid)
}

fn base() -> PathBuf {
    PathBuf::from(RELEASE)
}

fn settings_path() -> PathBuf {
    base().join("settings.json")
}

fn recovery_path() -> PathBuf {
    base().join("management.json")
}

fn source_path() -> PathBuf {
    base().join("source.json")
}

fn authority_store(id: &str) -> io::Result<PathBuf> {
    if id == "A" {
        Ok(Path::new(ROOT).join("authority"))
    } else {
        Ok(Path::new("/var/lib").join(node(id)?.account).join("device"))
    }
}

fn read_handle(file: File, limit: u64) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    file.take(limit + 1).read_to_end(&mut data)?;
    require(data.len() as u64 <= limit)?;
    Ok(data)
}

fn protected(path: &Path) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)?;
    let meta = file.metadata()?;
    require(
        meta.is_file()
            && meta.uid() == 0
            && meta.nlink() == 1
            && meta.mode() & 0o022 == 0
            && path.canonicalize()? == path,
    )?;
    read_handle(file, MAX_FILE)
}

fn owned_file(path: &Path, uid: u32) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)?;
    let meta = file.metadata()?;
    require(
        meta.is_file()
            && meta.uid() == uid
            && meta.mode() & 0o077 == 0
            && meta.nlink() == 1
            && path.canonicalize()? == path,
    )?;
    read_handle(file, MAX_FILE)
}

fn group_file(path: &Path, uid: u32, gid: u32, mode: u32) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)?;
    let meta = file.metadata()?;
    require(
        meta.is_file()
            && meta.uid() == uid
            && meta.gid() == gid
            && meta.mode() & 0o7777 == mode
            && meta.nlink() == 1
            && path.canonicalize()? == path,
    )?;
    read_handle(file, MAX_FILE)
}

fn read_json(path: &Path) -> io::Result<Value> {
    serde_json::from_slice(&protected(path)?).map_err(|_| invalid())
}

fn directory(path: &Path) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    require(
        meta.is_dir()
            && !meta.file_type().is_symlink()
            && meta.uid() == 0
            && meta.mode() & 0o022 == 0
            && path.canonicalize()? == path,
    )
}

fn manifest_entries(raw: &[u8]) -> io::Result<BTreeSet<PathBuf>> {
    let text = std::str::from_utf8(raw).map_err(|_| invalid())?;
    require(!text.is_empty() && text.len() <= MAX_FILE as usize)?;
    let mut entries = BTreeSet::new();
    for line in text.lines() {
        let (digest, name) = line.split_once("  ").ok_or_else(invalid)?;
        require(
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                && !name.is_empty()
                && !name.starts_with('/')
                && !name.contains('\\')
                && !name.bytes().any(|byte| byte.is_ascii_control())
                && name
                    .split('/')
                    .all(|part| !part.is_empty() && part != "." && part != ".."),
        )?;
        let relative = PathBuf::from(name);
        require(
            relative.is_relative()
                && relative
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)))
                && entries.insert(relative),
        )?;
        require(entries.len() <= 16384)?;
    }
    require(!entries.is_empty())?;
    Ok(entries)
}

async fn verify_release_directory(path: &Path) -> io::Result<()> {
    directory(path)?;
    let manifest = manifest_entries(&protected(&path.join("SHA256SUMS"))?)?;
    for relative in manifest {
        let file = path.join(relative);
        let meta = file.symlink_metadata()?;
        require(
            meta.is_file()
                && !meta.file_type().is_symlink()
                && meta.uid() == 0
                && meta.nlink() == 1
                && meta.mode() & 0o022 == 0
                && file.canonicalize()?.starts_with(path),
        )?;
    }
    let binary = command_path("sha256sum")?;
    let mut check = Command::new(binary);
    check
        .args(["--strict", "--quiet", "-c", "SHA256SUMS"])
        .current_dir(path)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LANG", "C")
        .stdin(SyncStdio::null())
        .stdout(SyncStdio::null())
        .stderr(SyncStdio::null())
        .kill_on_drop(true);
    let status = timeout(Duration::from_secs(30), check.status())
        .await
        .map_err(|_| invalid())??;
    require(status.success())
}

fn command_path(program: &str) -> io::Result<PathBuf> {
    require(
        !program.is_empty()
            && program
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
    )?;
    for dir in ["/usr/sbin", "/usr/bin", "/sbin", "/bin"] {
        let path = Path::new(dir).join(program);
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        if !meta.is_file()
            || meta.file_type().is_symlink()
            || meta.uid() != 0
            || meta.mode() & 0o022 != 0
            || meta.mode() & 0o111 == 0
            || path.canonicalize()? != path
        {
            return Err(invalid());
        }
        return Ok(path);
    }
    Err(invalid())
}

async fn child(
    program: &str,
    args: &[String],
    payload: &[u8],
    seconds: u64,
) -> io::Result<Vec<u8>> {
    let path = command_path(program)?;
    let output = timeout(Duration::from_secs(seconds), async {
        let mut child = Command::new(path)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .env("LANG", "C")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().ok_or_else(invalid)?;
        let stdout = child.stdout.take().ok_or_else(invalid)?;
        let writer = async move {
            let result = stdin.write_all(payload).await;
            drop(stdin);
            result
        };
        let reader = async move {
            let mut bounded = stdout.take((MAX_CHILD_OUTPUT + 1) as u64);
            let mut output = Vec::new();
            bounded.read_to_end(&mut output).await?;
            Ok::<Vec<u8>, io::Error>(output)
        };
        let (written, output) = tokio::join!(writer, reader);
        written?;
        let output = output?;
        if output.len() > MAX_CHILD_OUTPUT {
            let _ = child.kill().await;
            return Err(invalid());
        }
        require(child.wait().await?.success())?;
        Ok::<Vec<u8>, io::Error>(output)
    })
    .await
    .map_err(|_| invalid())??;
    Ok(output)
}

async fn call(program: &str, args: &[&str], seconds: u64) -> io::Result<Vec<u8>> {
    let owned = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    child(program, &owned, &[], seconds).await
}

async fn command(args: &[&str], seconds: u64) -> io::Result<Vec<u8>> {
    let (program, rest) = args.split_first().ok_or_else(invalid)?;
    call(program, rest, seconds).await
}

fn account(name: &str) -> io::Result<(u32, u32, String, String)> {
    let raw = fs::read_to_string("/etc/passwd")?;
    let mut rows = raw.lines().filter_map(|line| {
        let fields = line.split(':').collect::<Vec<_>>();
        (fields.len() == 7 && fields[0] == name).then_some(fields)
    });
    let row = rows.next().ok_or_else(invalid)?;
    require(rows.next().is_none())?;
    Ok((
        row[2].parse().map_err(|_| invalid())?,
        row[3].parse().map_err(|_| invalid())?,
        row[5].to_owned(),
        row[6].to_owned(),
    ))
}

fn service_account(name: &str) -> io::Result<(u32, u32)> {
    let (uid, gid, home, shell) = account(name)?;
    require(uid > 0 && gid > 0 && home == "/nonexistent" && shell == "/usr/sbin/nologin")?;
    Ok((uid, gid))
}

fn local_account(name: &str) -> io::Result<(u32, u32)> {
    let (uid, gid, _, _) = account(name)?;
    require(uid > 0 && gid > 0)?;
    Ok((uid, gid))
}

fn no_supplementary_groups(name: &str, primary_gid: u32) -> io::Result<()> {
    let groups = fs::read_to_string("/etc/group")?;
    for row in groups
        .lines()
        .map(|line| line.split(':').collect::<Vec<_>>())
    {
        if row.len() != 4 || row[0].is_empty() {
            continue;
        }
        let gid = row[2].parse::<u32>().map_err(|_| invalid())?;
        if gid != primary_gid && row[3].split(',').any(|member| member == name) {
            return Err(invalid());
        }
    }
    Ok(())
}

fn private_ipv4(text: &str) -> io::Result<Ipv4Addr> {
    let ip = text.parse::<Ipv4Addr>().map_err(|_| invalid())?;
    let [a, b, _, _] = ip.octets();
    require(a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168))?;
    Ok(ip)
}

fn public_key(value: &str) -> io::Result<String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(value)
        .map_err(|_| invalid())?;
    require(bytes.len() == 32 && bytes.iter().any(|byte| *byte != 0))?;
    require(base64::engine::general_purpose::STANDARD.encode(&bytes) == value)?;
    Ok(value.to_owned())
}

fn identity(role: &str) -> io::Result<Value> {
    let (uid, _) = local_account(if role == "A" {
        SIGNER
    } else {
        node(role)?.account
    })?;
    let dir = authority_store(role)?;
    let meta = dir.symlink_metadata()?;
    require(
        meta.is_dir()
            && !meta.file_type().is_symlink()
            && meta.uid() == uid
            && meta.mode() & 0o077 == 0
            && dir.canonicalize()? == dir,
    )?;
    let identity_path = dir.join("identity.json");
    let private_path = dir.join("private.pk8");
    let public_path = dir.join("public.key");
    for path in [&identity_path, &private_path, &public_path] {
        let meta = path.symlink_metadata()?;
        require(
            meta.is_file()
                && !meta.file_type().is_symlink()
                && meta.uid() == uid
                && meta.mode() & 0o077 == 0
                && meta.nlink() == 1
                && path.canonicalize()? == *path,
        )?;
    }
    let obj: Value =
        serde_json::from_slice(&owned_file(&identity_path, uid)?).map_err(|_| invalid())?;
    let local = if role == "A" {
        Value::Null
    } else {
        json!(role)
    };
    require(obj["network"] == NETWORK && obj["local"] == local)?;
    let pub_key = public_key(obj["public"].as_str().ok_or_else(invalid)?)?;
    require(fs::read_to_string(&public_path)?.trim() == pub_key)?;
    let root_key = public_key(obj["root"].as_str().ok_or_else(invalid)?)?;
    require((root_key == pub_key) == (role == "A"))?;
    Ok(obj)
}

fn scope_value() -> Value {
    json!({
        "source":"B", "agent":"observer", "node":"C", "version":2,
        "read_hostname":true, "read_resources":true
    })
}

fn route() -> Value {
    json!({"source":"B","target":"C","service":"node-read-v1"})
}

fn config_plan(
    role: &str,
    original: &Value,
    key: Option<&str>,
    source: Option<&Value>,
) -> io::Result<BTreeMap<PathBuf, Value>> {
    let mut cfg = original.clone();
    let mut files = BTreeMap::new();
    if role == "A" {
        require(
            cfg["read_windows"] == json!([scope_value()])
                && cfg.get("device_roster").is_none()
                && cfg["nodes"].is_object()
                && cfg["nodes"].get("B").is_some()
                && cfg["nodes"].get("C").is_some(),
        )?;
        cfg["read_windows"] = json!([{
            "source":"B", "agent":"observer", "node":"C", "version":3,
            "read_hostname":true, "read_resources":true
        }]);
        cfg["device_roster"] =
            json!({"file":format!("{FEED}/current.signed"),"recipients":["C","B"]});
        files.insert(settings_path(), cfg);
        return Ok(files);
    }

    require(matches!(role, "B" | "C"))?;
    let expected_version = if role == "B" { 1 } else { 2 };
    require(
        cfg["node"] == role
            && cfg["version"].as_i64() == Some(expected_version)
            && cfg.get("device_reads").is_none()
            && cfg.get("device_client").is_none(),
    )?;
    let callers = cfg["callers"].as_array().ok_or_else(invalid)?.clone();
    require(
        callers.len() == if role == "C" { 2 } else { 1 }
            && callers[0]["source"] == "A"
            && callers[0]["agent"] == "controller",
    )?;
    exact_keys(
        &callers[0],
        &[
            "source",
            "agent",
            "token_file",
            "read_hostname",
            "read_resources",
        ],
    )?;
    require(
        callers[0]["token_file"]
            .as_str()
            .is_some_and(|v| !v.is_empty())
            && callers[0]["read_hostname"] == true
            && callers[0]["read_resources"] == true,
    )?;
    let service = node(role)?;
    let state = Path::new("/var/lib").join(service.account);
    let listen = cfg["listen"].as_str().ok_or_else(invalid)?;
    let (address, port) = listen.rsplit_once(':').ok_or_else(invalid)?;
    let address = private_ipv4(address)?;
    require(port.parse::<u16>().map_err(|_| invalid())? == TARGET)?;
    require(
        Path::new(cfg["audit_file"].as_str().ok_or_else(invalid)?).parent()
            == Some(state.as_path()),
    )?;

    let old_version = cfg["version"].as_i64().ok_or_else(invalid)?;
    cfg["version"] = json!(old_version + 1);
    let mut safe = cfg.clone();
    safe["version"] = json!(old_version + 2);
    safe["callers"] = json!([callers[0].clone()]);
    files.insert(settings_path(), cfg.clone());
    files.insert(recovery_path(), safe);

    let key = public_key(key.ok_or_else(invalid)?)?;
    let pin = json!({"directory":state.join("device").display().to_string(),"network":NETWORK,"authority":key});
    if role == "C" {
        let b = &callers[1];
        let allowed = [
            "source",
            "agent",
            "token_file",
            "read_window_key",
            "read_hostname",
            "read_resources",
            "require_deadline",
        ]
        .into_iter()
        .collect::<BTreeSet<_>>();
        let fields = b.as_object().ok_or_else(invalid)?;
        require(fields.keys().map(String::as_str).collect::<BTreeSet<_>>() == allowed)?;
        require(
            b["source"] == "B"
                && b["agent"] == "observer"
                && b["read_window_key"].as_str().is_some_and(|v| !v.is_empty())
                && b["read_hostname"] == true
                && b["read_resources"] == true
                && b["require_deadline"] == true,
        )?;
        let mut reads = pin;
        reads["listen"] = json!(TARGET);
        reads["shared"] = json!(true);
        reads["source"] = json!("B");
        cfg["device_reads"] = reads;
        files.insert(settings_path(), cfg);
    } else {
        let mut src = source.ok_or_else(invalid)?.clone();
        require(src["source"] == "B")?;
        let source_nodes = src["nodes"].as_object().ok_or_else(invalid)?;
        require(source_nodes.len() == 1 && source_nodes.contains_key("C"))?;
        let agents = src["agents"].as_object().ok_or_else(invalid)?;
        require(agents.len() == 1 && agents.contains_key("observer"))?;
        require(
            src["agents"]["observer"]["nodes"] == json!(["C"])
                && src["agents"]["observer"]["resource_nodes"] == json!(["C"]),
        )?;
        let endpoint = &src["nodes"]["C"];
        let dest = private_ipv4(endpoint["private_ip"].as_str().ok_or_else(invalid)?)?;
        require(address != dest)?;
        let url = endpoint["endpoint"].as_str().ok_or_else(invalid)?;
        let host = url
            .strip_prefix("https://")
            .and_then(|v| v.strip_suffix(&format!(":{TARGET}")))
            .ok_or_else(invalid)?;
        require(
            !host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
                && !host.starts_with('.')
                && !host.ends_with('.')
                && !host.contains("..")
                && endpoint["agent_token_files"]
                    .as_object()
                    .is_some_and(|m| m.len() == 1 && m.contains_key("observer")),
        )?;
        let mut client = pin;
        client["target"] = json!("C");
        client["listen"] = json!(PORT);
        client["remote"] = json!(format!("{dest}:{TARGET}"));
        cfg["device_client"] = client;
        src["nodes"]["C"]["endpoint"] = json!(format!("https://{host}:{PORT}"));
        src["nodes"]["C"]["private_ip"] = json!("127.0.0.1");
        files.insert(settings_path(), cfg);
        files.insert(source_path(), src);
    }
    Ok(files)
}

fn config_plan_for(role: &str) -> io::Result<BTreeMap<PathBuf, Value>> {
    let old = read_json(Path::new(node(role)?.settings))?;
    let key = if role == "A" {
        None
    } else {
        Some(
            identity(role)?["root"]
                .as_str()
                .ok_or_else(invalid)?
                .to_owned(),
        )
    };
    let source = if role == "B" {
        Some(read_json(&Path::new(R1).join("source.json"))?)
    } else {
        None
    };
    config_plan(role, &old, key.as_deref(), source.as_ref())
}

fn put_owned(path: &Path, data: &[u8], mode: u32, uid: u32, gid: u32) -> io::Result<()> {
    require(data.len() as u64 <= MAX_FILE)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(invalid)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    rustix::fs::fchown(
        tmp.as_file(),
        Some(rustix::process::Uid::from_raw(uid)),
        Some(rustix::process::Gid::from_raw(gid)),
    )?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode))?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    File::open(parent)?.sync_all()
}

fn put(path: &Path, data: &[u8], mode: u32, gid: u32) -> io::Result<()> {
    put_owned(path, data, mode, 0, gid)
}

fn create_directory(path: &Path, mode: u32, uid: u32, gid: u32) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(false).mode(mode);
    builder.create(path)?;
    let dir = File::open(path)?;
    rustix::fs::fchown(
        &dir,
        Some(rustix::process::Uid::from_raw(uid)),
        Some(rustix::process::Gid::from_raw(gid)),
    )?;
    dir.set_permissions(fs::Permissions::from_mode(mode))?;
    dir.sync_all()?;
    File::open(path.parent().ok_or_else(invalid)?)?.sync_all()
}

fn private_directory(path: &Path, uid: u32, gid: u32, mode: u32) -> io::Result<()> {
    match path.symlink_metadata() {
        Ok(meta) => require(
            meta.is_dir()
                && !meta.file_type().is_symlink()
                && meta.uid() == uid
                && meta.gid() == gid
                && meta.mode() & 0o7777 == mode
                && path.canonicalize()? == path,
        ),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            create_directory(path, mode, uid, gid)?;
            require(path.canonicalize()? == path)
        }
        Err(e) => Err(e),
    }
}

fn timer(role: &str) -> io::Result<String> {
    require(matches!(role, "A" | "B" | "C"))?;
    Ok(format!("{TIMER_PREFIX}{}", role.to_ascii_lowercase()))
}

fn service_override(unit: &str) -> PathBuf {
    Path::new(SYSTEM)
        .join(format!("{unit}.service.d"))
        .join(LABEL)
}

fn dropin(line: &str) -> Vec<u8> {
    format!("{DROPIN}{line}\n").into_bytes()
}

fn unit_line(role: &str, unit: &str, safe: bool) -> io::Result<String> {
    require(matches!(role, "A" | "B" | "C"))?;
    if role == "B" && unit == PEER && !safe {
        return Ok(format!(
            "{RELEASE}/clusterpilot controller {RELEASE}/source.json"
        ));
    }
    let config = if safe {
        "management.json"
    } else {
        "settings.json"
    };
    let binary = if unit == PEER || role == "A" {
        "clusterpilot"
    } else {
        "clusterpilot-node"
    };
    if binary == "clusterpilot" {
        Ok(format!("{RELEASE}/{binary} controller {RELEASE}/{config}"))
    } else {
        Ok(format!("{RELEASE}/{binary} {RELEASE}/{config}"))
    }
}

fn managed(role: &str, safe: bool) -> io::Result<BTreeMap<PathBuf, Vec<u8>>> {
    let n = node(role)?;
    let mut paths = BTreeMap::new();
    paths.insert(
        service_override(n.unit),
        dropin(&unit_line(role, n.unit, safe)?),
    );
    if role == "B" && !safe {
        paths.insert(
            service_override(PEER),
            dropin(&unit_line(role, PEER, false)?),
        );
    }
    Ok(paths)
}

fn units(role: &str) -> io::Result<Vec<&'static str>> {
    let n = node(role)?;
    Ok(if role == "B" {
        vec![n.unit, PEER]
    } else {
        vec![n.unit]
    })
}

async fn runuser(role: &str, args: &[String]) -> io::Result<Vec<u8>> {
    let account = if role == "A" {
        SIGNER
    } else {
        node(role)?.account
    };
    let mut command_args = vec!["-u".to_owned(), account.to_owned(), "--".to_owned()];
    command_args.push(format!("{RELEASE}/clusterpilot-device"));
    command_args.extend(args.iter().cloned());
    child("runuser", &command_args, &[], 15).await
}

async fn device(role: &str, action: &str, args: &[String]) -> io::Result<Value> {
    let mut command_args = vec![
        action.to_owned(),
        authority_store(role)?.display().to_string(),
    ];
    command_args.extend(args.iter().cloned());
    let output = runuser(role, &command_args).await?;
    serde_json::from_slice(&output).map_err(|_| invalid())
}

async fn active(unit: &str, expected: &Path) -> io::Result<()> {
    let pid_raw = call("systemctl", &["show", unit, "-p", "MainPID", "--value"], 8).await?;
    let pid = std::str::from_utf8(&pid_raw)
        .map_err(|_| invalid())?
        .trim()
        .parse::<u32>()
        .map_err(|_| invalid())?;
    require(pid > 1)?;
    require(Path::new(&format!("/proc/{pid}/exe")).canonicalize()? == expected)?;
    let _ = call("systemctl", &["is-active", "--quiet", unit], 8).await?;
    Ok(())
}

fn old_override(unit: &str) -> PathBuf {
    Path::new(SYSTEM).join(format!("{unit}.service.d")).join(
        if unit == PEER || unit == NODES[0].unit {
            "96-clusterpilot-transport.conf"
        } else {
            "90-clusterpilot-continuity.conf"
        },
    )
}

fn previous_command(role: &str, unit: &str) -> io::Result<(PathBuf, PathBuf)> {
    let settings = if unit == PEER {
        Path::new(R1).join("source.json")
    } else {
        PathBuf::from(node(role)?.settings)
    };
    let binary = if unit == PEER || role == "A" {
        Path::new(R6).join("clusterpilot")
    } else {
        Path::new(R4).join("clusterpilot-node")
    };
    Ok((binary, settings))
}

async fn scope_limit(role: &str, before: bool, maximum: &str) -> io::Result<()> {
    for unit in units(role)? {
        let (binary, settings) = previous_command(role, unit)?;
        let expected = if unit == PEER || role == "A" {
            format!("{} controller {}", binary.display(), settings.display())
        } else {
            format!("{} {}", binary.display(), settings.display())
        };
        let old = old_override(unit);
        require(protected(&old)? == dropin(&expected))?;
        let active_names = fs::read_dir(old.parent().ok_or_else(invalid)?)?
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.ends_with(".conf"));
        let upper = if before {
            old.file_name().ok_or_else(invalid)?
        } else {
            Path::new(maximum).as_os_str()
        };
        require(
            active_names
                .into_iter()
                .all(|name| Path::new(&name) <= Path::new(upper)),
        )?;
        if before {
            active(unit, &binary).await?;
        }
    }
    if role == "A" && before {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
        let db = Connection::open_with_flags(
            "file:/var/lib/clusterpilot-agent/web-chat.sqlite3?mode=ro",
            flags,
        )
        .map_err(|_| invalid())?;
        require(
            db.query_row(
                "SELECT 1 FROM turns WHERE state='working' LIMIT 1",
                [],
                |_| Ok(()),
            )
            .optional()
            .map_err(|_| invalid())?
            .is_none(),
        )?;
    }
    if matches!(role, "B" | "C") && before {
        let cfg = read_json(Path::new(node(role)?.settings))?;
        let floor_path = format!("{}.policy", cfg["audit_file"].as_str().ok_or_else(invalid)?);
        let floor = read_json(Path::new(&floor_path))?;
        require(floor["version"] == cfg["version"] && floor["node"] == role)?;
    }
    if role == "B" && before {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT))?;
        drop(listener);
    }
    Ok(())
}

async fn scope(role: &str, before: bool) -> io::Result<()> {
    scope_limit(role, before, LABEL).await
}

async fn check_device(role: &str, initial: bool) -> io::Result<Value> {
    let local = identity(role)?;
    let status = device(role, "check", &[]).await?;
    let signed_path = authority_store(role)?.join("current.signed");
    let signed = owned_file(
        &signed_path,
        local_account(if role == "A" {
            SIGNER
        } else {
            node(role)?.account
        })?
        .0,
    )?;
    let signed_json: Value = serde_json::from_slice(&signed).map_err(|_| invalid())?;
    let roster = &signed_json["body"]["roster"];
    require(
        roster["version"] == status["version"]
            && roster["network"] == NETWORK
            && status["stage"] == "verified",
    )?;
    if initial {
        let devices = roster["devices"].as_array().ok_or_else(invalid)?;
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        require(
            roster["routes"] == json!([route()])
                && roster["version"].as_u64().is_some_and(|v| v > 0)
                && roster["expires_unix"]
                    .as_i64()
                    .is_some_and(|v| v > now + 3600)
                && devices.len() == 2
                && devices
                    .iter()
                    .all(|d| d["expires_unix"].as_i64().is_some_and(|v| v > now + 3600))
                && {
                    let ids = devices
                        .iter()
                        .filter_map(|d| d["id"].as_str())
                        .collect::<BTreeSet<_>>();
                    ids == BTreeSet::from(["B", "C"])
                },
        )?;
        if role != "A" {
            require(
                devices
                    .iter()
                    .any(|d| d["id"] == role && d["public"] == local["public"]),
            )?;
        } else {
            let first = read_json(&base().join("first.json"))?;
            require(roster["devices"] == first["devices"])?;
        }
    }
    if role == "A" {
        let feed_path = Path::new(FEED).join("current.signed");
        let feed_meta = feed_path.symlink_metadata()?;
        let (_, feed_gid) = local_account("cp-controller")?;
        let (signer_uid, _) = service_account(SIGNER)?;
        require(feed_meta.is_file() && !feed_meta.file_type().is_symlink())?;
        require(group_file(&feed_path, signer_uid, feed_gid, 0o640)? == signed)?;
        let _ = call(
            "systemctl",
            &["is-active", "--quiet", "clusterpilot-device-renew.timer"],
            6,
        )
        .await?;
    }
    let mut report = status;
    report["sha256"] = json!(sha(&signed));
    Ok(report)
}

fn exact_keys(value: &Value, keys: &[&str]) -> io::Result<()> {
    let obj = value.as_object().ok_or_else(invalid)?;
    let expected = keys.iter().copied().collect::<BTreeSet<_>>();
    require(obj.keys().map(String::as_str).collect::<BTreeSet<_>>() == expected)
}

async fn signer_setup() -> io::Result<(u32, u32)> {
    let signer = match service_account(SIGNER) {
        Ok(value) => value,
        Err(_) => {
            require(!Path::new(ROOT).exists() && !Path::new(FEED).exists())?;
            let _ = command(
                &[
                    "useradd",
                    "--system",
                    "--user-group",
                    "--no-create-home",
                    "--home-dir",
                    "/nonexistent",
                    "--shell",
                    "/usr/sbin/nologin",
                    SIGNER,
                ],
                30,
            )
            .await?;
            service_account(SIGNER)?
        }
    };
    no_supplementary_groups(SIGNER, signer.1)?;
    let (controller_uid, controller_gid) = local_account("cp-controller")?;
    require(controller_uid != signer.0)?;
    for folder in [Path::new(ROOT), Path::new(FEED)] {
        match folder.symlink_metadata() {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let (uid, gid, mode) = if folder == Path::new(ROOT) {
                    (signer.0, signer.1, 0o700)
                } else {
                    (signer.0, controller_gid, 0o2750)
                };
                private_directory(folder, uid, gid, mode)?;
            }
            Err(e) => return Err(e),
        }
    }
    private_directory(Path::new(ROOT), signer.0, signer.1, 0o700)?;
    private_directory(Path::new(FEED), signer.0, controller_gid, 0o2750)?;
    Ok(signer)
}

async fn initialize(role: &str, input: &[u8]) -> io::Result<String> {
    if role == "A" {
        let _ = signer_setup().await?;
        if !authority_store(role)?.exists() {
            require(!Path::new(FEED).join("current.signed").exists())?;
            let _ = device(role, "authority", &[NETWORK.to_owned()]).await?;
        }
    } else {
        require(!input.is_empty() && input.len() <= 100)?;
        let key_text = std::str::from_utf8(input).map_err(|_| invalid())?;
        let key = public_key(key_text)?;
        let root_key = base().join("authority.pub");
        match root_key.symlink_metadata() {
            Ok(_) => require(protected(&root_key)? == key.as_bytes())?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                put(&root_key, key.as_bytes(), 0o644, 0)?;
            }
            Err(e) => return Err(e),
        }
        if !authority_store(role)?.exists() {
            let _ = device(
                role,
                "enroll",
                &[
                    NETWORK.to_owned(),
                    role.to_owned(),
                    root_key.display().to_string(),
                ],
            )
            .await?;
        }
        require(identity(role)?["root"] == key)?;
    }
    Ok(identity(role)?["public"]
        .as_str()
        .ok_or_else(invalid)?
        .to_owned())
}

async fn issue(role: &str, input: &[u8]) -> io::Result<()> {
    require(role == "A" && input.len() <= 2048)?;
    scope(role, true).await?;
    let item: Value = serde_json::from_slice(input).map_err(|_| invalid())?;
    exact_keys(&item, &["B", "C", "expires_unix"])?;
    let end = item["expires_unix"].as_i64().ok_or_else(invalid)?;
    let start = time::OffsetDateTime::now_utc().unix_timestamp() - 2;
    require(start + WEEK < end && end <= start + 366 * 86400)?;
    let a = identity("A")?;
    let b = public_key(item["B"].as_str().ok_or_else(invalid)?)?;
    let c = public_key(item["C"].as_str().ok_or_else(invalid)?)?;
    let mut keys = [
        b.clone(),
        c.clone(),
        a["public"].as_str().ok_or_else(invalid)?.to_owned(),
    ];
    keys.sort();
    require(keys.windows(2).all(|w| w[0] != w[1]))?;
    let policy = json!({
        "network":NETWORK,
        "version":1,
        "issued_unix":start,
        "expires_unix":start + WEEK,
        "devices":[
            {"id":"B","public":b,"expires_unix":end},
            {"id":"C","public":c,"expires_unix":end}
        ],
        "routes":[route()]
    });
    let (_, signer_gid) = service_account(SIGNER)?;
    let path = base().join("first.json");
    match path.symlink_metadata() {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            put(&path, &serde_json::to_vec(&policy)?, 0o640, signer_gid)?;
        }
        Err(e) => return Err(e),
    }
    let first = read_json(&path)?;
    let first_end = first["expires_unix"].as_i64().ok_or_else(invalid)?;
    let first_start = first["issued_unix"].as_i64().ok_or_else(invalid)?;
    let mut expected = policy.clone();
    expected["issued_unix"] = json!(first_start);
    expected["expires_unix"] = json!(first_end);
    require(first == expected && first_end > start)?;
    let roster_file = authority_store(role)?.join("current.signed");
    if !roster_file.exists() {
        let _ = device(role, "sign", &[path.display().to_string()]).await?;
    }
    let current = device(role, "check", &[]).await?;
    let signed: Value =
        serde_json::from_slice(&owned_file(&roster_file, service_account(SIGNER)?.0)?)
            .map_err(|_| invalid())?;
    require(current["version"] == 1 && signed["body"]["roster"] == first)
}

async fn install_renewal() -> io::Result<()> {
    for suffix in ["service", "timer"] {
        let source = if suffix == "service" {
            base().join("device-renew.service.in")
        } else {
            base().join("device-renew.timer")
        };
        let expected = if suffix == "service" {
            // Replace the single build-time prefix without interpreting unit text.
            let original = protected(&source)?;
            let text = std::str::from_utf8(&original).map_err(|_| invalid())?;
            require(text.matches("@BASE@").count() == 1)?;
            text.replace("@BASE@", RELEASE).into_bytes()
        } else {
            protected(&source)?
        };
        let target = Path::new(SYSTEM).join(format!("{RENEW}.{suffix}"));
        match target.symlink_metadata() {
            Ok(_) => require(protected(&target)? == expected)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                put(&target, &expected, 0o644, 0)?;
            }
            Err(e) => return Err(e),
        }
    }
    let _ = command(&["systemctl", "daemon-reload"], 20).await?;
    let _ = command(
        &["systemctl", "start", "clusterpilot-device-renew.service"],
        30,
    )
    .await?;
    let _ = command(
        &[
            "systemctl",
            "enable",
            "--now",
            "clusterpilot-device-renew.timer",
        ],
        30,
    )
    .await?;
    let _ = command(
        &["systemctl", "is-active", "clusterpilot-device-renew.timer"],
        8,
    )
    .await?;
    Ok(())
}

async fn apply(role: &str, input: &[u8]) -> io::Result<()> {
    require(matches!(role, "B" | "C") && !input.is_empty() && input.len() <= 65536)?;
    scope(role, true).await?;
    let account = node(role)?.account;
    let (_, gid) = local_account(account)?;
    let path = base().join("first.signed");
    put(&path, input, 0o640, gid)?;
    let _ = device(role, "apply", &[path.display().to_string()]).await?;
    require(
        owned_file(
            &authority_store(role)?.join("current.signed"),
            local_account(account)?.0,
        )? == input,
    )?;
    let _ = check_device(role, true).await?;
    Ok(())
}

async fn check_time_sync() -> io::Result<()> {
    let result = call(
        "timedatectl",
        &["show", "-p", "NTPSynchronized", "--value"],
        5,
    )
    .await?;
    require(result.trim_ascii() == b"yes")
}

async fn stage(role: &str, create: bool) -> io::Result<()> {
    scope(role, true).await?;
    let _ = check_device(role, true).await?;
    for (path, value) in config_plan_for(role)? {
        let gid = if path == source_path() {
            0
        } else {
            local_account(node(role)?.account)?.1
        };
        let mode = if path == source_path() { 0o644 } else { 0o640 };
        if create {
            match path.symlink_metadata() {
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    put(&path, &serde_json::to_vec(&value)?, mode, gid)?;
                }
                Err(e) => return Err(e),
            }
        }
        require(read_json(&path)? == value)?;
    }
    check_time_sync().await
}

async fn arm(role: &str) -> io::Result<()> {
    let timer = timer(role)?;
    let executable = std::env::current_exe()?;
    require(executable.parent() == Some(base().as_path()))?;
    let executable = executable.to_str().ok_or_else(invalid)?;
    let unit_arg = format!("--unit={timer}");
    let _ = command(
        &[
            "systemd-run",
            "--quiet",
            "--collect",
            "--on-active=12m",
            "--timer-property=AccuracySec=1s",
            unit_arg.as_str(),
            executable,
            role,
            "rollback",
        ],
        20,
    )
    .await?;
    let timer_unit = format!("{timer}.timer");
    let _ = call("systemctl", &["is-active", &timer_unit], 8).await?;
    Ok(())
}

async fn disarm(role: &str) -> io::Result<()> {
    let timer = format!("{}.timer", timer(role)?);
    let _ = call("systemctl", &["is-active", &timer], 8).await?;
    let _ = call("systemctl", &["stop", &timer], 15).await?;
    Ok(())
}

fn ensure_dropin_directory(unit: &str) -> io::Result<PathBuf> {
    let parent = Path::new(SYSTEM).join(format!("{unit}.service.d"));
    match parent.symlink_metadata() {
        Ok(meta) => require(
            meta.is_dir()
                && !meta.file_type().is_symlink()
                && meta.uid() == 0
                && meta.mode() & 0o022 == 0
                && parent.canonicalize()? == parent,
        )?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(false).mode(0o755);
            builder.create(&parent)?;
            File::open(&parent)?.sync_all()?;
        }
        Err(e) => return Err(e),
    }
    Ok(parent.join(LABEL))
}

async fn restart(role: &str, recovering: bool) -> io::Result<()> {
    let _ = command(&["systemctl", "daemon-reload"], 20).await?;
    for unit in units(role)? {
        let _ = call("systemctl", &["restart", unit], 30).await?;
        sleep(Duration::from_secs(1)).await;
        let expected = if recovering && (unit == PEER || role == "A") {
            Path::new(R6).join("clusterpilot")
        } else if unit == PEER || role == "A" {
            Path::new(RELEASE).join("clusterpilot")
        } else {
            Path::new(RELEASE).join("clusterpilot-node")
        };
        active(unit, &expected).await?;
    }
    Ok(())
}

async fn rollback(role: &str) -> io::Result<()> {
    scope(role, false).await?;
    let paths = managed(role, false)?;
    let recovery = if matches!(role, "B" | "C") {
        managed(role, true)?
    } else {
        BTreeMap::new()
    };
    let mut any = false;
    for (path, content) in &paths {
        match path.symlink_metadata() {
            Ok(_) => {
                any = true;
                let current = protected(path)?;
                require(
                    current == *content
                        || recovery
                            .get(path)
                            .is_some_and(|expected| *expected == current),
                )?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    if !any {
        let timer_unit = format!("{}.timer", timer(role)?);
        let _ = call("systemctl", &["stop", &timer_unit], 15).await;
        return Ok(());
    }
    if matches!(role, "B" | "C") {
        let old = read_json(Path::new(node(role)?.settings))?;
        let safe = read_json(&recovery_path())?;
        let old_callers = old["callers"].as_array().ok_or_else(invalid)?;
        require(!old_callers.is_empty())?;
        let mut expected = old.clone();
        expected["version"] = json!(old["version"].as_i64().ok_or_else(invalid)? + 2);
        expected["callers"] = json!([old_callers[0].clone()]);
        require(
            safe == expected
                && safe["callers"][0]["source"] == "A"
                && safe["callers"][0]["agent"] == "controller",
        )?;
        let floor = read_json(Path::new(&format!(
            "{}.policy",
            old["audit_file"].as_str().ok_or_else(invalid)?
        )))?;
        require(
            floor["node"] == role
                && floor["version"]
                    .as_i64()
                    .is_some_and(|v| v <= safe["version"].as_i64().unwrap_or_default()),
        )?;
    }
    for (path, _) in paths {
        if let Some(content) = recovery.get(&path) {
            put(&path, content, 0o644, 0)?;
        } else {
            fs::remove_file(&path)?;
            File::open(path.parent().ok_or_else(invalid)?)?.sync_all()?;
        }
    }
    restart(role, true).await?;
    for unit in units(role)? {
        let expected = if unit == PEER || role == "A" {
            Path::new(R6).join("clusterpilot")
        } else {
            Path::new(RELEASE).join("clusterpilot-node")
        };
        active(unit, &expected).await?;
    }
    if matches!(role, "B" | "C") {
        let old = read_json(Path::new(node(role)?.settings))?;
        let floor = read_json(Path::new(&format!(
            "{}.policy",
            old["audit_file"].as_str().ok_or_else(invalid)?
        )))?;
        let safe = read_json(&recovery_path())?;
        require(floor["version"] == safe["version"])?;
    }
    let timer_unit = format!("{}.timer", timer(role)?);
    let _ = call("systemctl", &["stop", &timer_unit], 15).await;
    Ok(())
}

async fn verify_active(role: &str, initial: bool) -> io::Result<Value> {
    scope(role, false).await?;
    for (path, content) in managed(role, false)? {
        require(protected(&path)? == content)?;
    }
    for (path, values) in config_plan_for(role)? {
        require(read_json(&path)? == values)?;
    }
    for unit in units(role)? {
        let expected = if unit == PEER || role == "A" {
            Path::new(RELEASE).join("clusterpilot")
        } else {
            Path::new(RELEASE).join("clusterpilot-node")
        };
        active(unit, &expected).await?;
    }
    if matches!(role, "B" | "C") {
        let cfg = read_json(&settings_path())?;
        let floor = read_json(Path::new(&format!(
            "{}.policy",
            cfg["audit_file"].as_str().ok_or_else(invalid)?
        )))?;
        require(
            floor["version"] == cfg["version"]
                && floor["node"] == role
                && (role != "C" || floor["device_required"] == true),
        )?;
    }
    check_device(role, initial).await
}

fn read_stdin(limit: usize) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    io::stdin()
        .take((limit + 1) as u64)
        .read_to_end(&mut data)?;
    require(data.len() <= limit)?;
    Ok(data)
}

async fn execute(role: &str, action: &str) -> io::Result<()> {
    require(rustix::process::geteuid().is_root() && base() == Path::new(RELEASE))?;
    restrict();
    for folder in [base(), PathBuf::from(R4)]
        .into_iter()
        .chain((role != "C").then(|| PathBuf::from(R6)))
        .chain((role == "B").then(|| PathBuf::from(R1)))
    {
        verify_release_directory(&folder).await?;
    }
    let _lock = lock(&base())?;
    match action {
        "prepare" => scope(role, true).await?,
        "init" => {
            require(!io::stdout().is_terminal())?;
            let input = read_stdin(100)?;
            let key = initialize(role, &input).await?;
            io::stdout().write_all(key.as_bytes())?;
            io::stdout().flush()?;
            return Ok(());
        }
        "issue" => issue(role, &read_stdin(2048)?).await?,
        "enable" => {
            require(role == "A")?;
            scope(role, true).await?;
            install_renewal().await?;
            let _ = check_device(role, true).await?;
        }
        "export" => {
            require(role == "A" && !io::stdout().is_terminal())?;
            let _ = check_device(role, false).await?;
            let (_, gid) = local_account("cp-controller")?;
            let (uid, _) = service_account(SIGNER)?;
            let bytes = group_file(&Path::new(FEED).join("current.signed"), uid, gid, 0o640)?;
            io::stdout().write_all(&bytes)?;
            io::stdout().flush()?;
            return Ok(());
        }
        "apply" => apply(role, &read_stdin(65536)?).await?,
        "stage" => stage(role, true).await?,
        "activate" => {
            stage(role, false).await?;
            let paths = managed(role, false)?;
            for unit in units(role)? {
                let path = ensure_dropin_directory(unit)?;
                require(!path.exists())?;
            }
            arm(role).await?;
            let switched = async {
                for unit in units(role)? {
                    let path = ensure_dropin_directory(unit)?;
                    let content = paths.get(&path).ok_or_else(invalid)?;
                    put(&path, content, 0o644, 0)?;
                }
                restart(role, false).await?;
                let _ = verify_active(role, true).await?;
                Ok::<(), io::Error>(())
            }
            .await;
            if let Err(error) = switched {
                rollback(role).await?;
                return Err(error);
            }
        }
        "rollback" => rollback(role).await?,
        "confirm" | "verify" => {
            let report = verify_active(role, action == "confirm").await?;
            if action == "confirm" {
                disarm(role).await?;
            }
            println!("{}", serde_json::to_string(&report)?);
        }
        _ => return Err(invalid()),
    }
    println!("{role} {action} ok");
    Ok(())
}

fn listener_override(role: &str) -> io::Result<PathBuf> {
    require(matches!(role, "B" | "C"))?;
    Ok(service_override(node(role)?.unit).with_file_name(LISTENER_LABEL))
}

fn listener_desired(role: &str) -> io::Result<Vec<u8>> {
    let _ = node(role)?;
    Ok(dropin(&format!(
        "{LISTENER_RELEASE}/clusterpilot-node {RELEASE}/settings.json"
    )))
}

async fn arm_listener(role: &str) -> io::Result<()> {
    let timer = format!(
        "clusterpilot-restore-listener-{}",
        role.to_ascii_lowercase()
    );
    let timer_arg = format!("--unit={timer}");
    let executable = std::env::current_exe()?;
    require(executable.parent() == Some(Path::new(LISTENER_RELEASE)))?;
    let executable = executable.to_str().ok_or_else(invalid)?;
    let _ = command(
        &[
            "systemd-run",
            "--quiet",
            "--collect",
            "--on-active=12m",
            "--timer-property=AccuracySec=1s",
            &timer_arg,
            executable,
            role,
            "rollback",
        ],
        20,
    )
    .await?;
    let timer_unit = format!("{timer}.timer");
    let _ = call("systemctl", &["is-active", &timer_unit], 8).await?;
    Ok(())
}

async fn stop_listener_timer(role: &str) -> io::Result<()> {
    let timer_unit = format!(
        "clusterpilot-restore-listener-{}.timer",
        role.to_ascii_lowercase()
    );
    let _ = call("systemctl", &["stop", &timer_unit], 15).await;
    Ok(())
}

async fn verify_listener(role: &str, installed: bool) -> io::Result<Value> {
    scope_limit(role, false, LISTENER_LABEL).await?;
    for (path, content) in managed(role, false)? {
        require(protected(&path)? == content)?;
    }
    for (path, values) in config_plan_for(role)? {
        require(read_json(&path)? == values)?;
    }
    let override_path = listener_override(role)?;
    match override_path.symlink_metadata() {
        Ok(_) => require(installed && protected(&override_path)? == listener_desired(role)?)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => require(!installed)?,
        Err(error) => return Err(error),
    }
    let config = read_json(&settings_path())?;
    let floor = read_json(Path::new(&format!(
        "{}.policy",
        config["audit_file"].as_str().ok_or_else(invalid)?
    )))?;
    require(
        floor["node"] == role
            && floor["version"] == config["version"]
            && (role != "C" || floor["device_required"] == true),
    )?;
    for unit in units(role)? {
        let expected = if unit == PEER {
            Path::new(RELEASE).join("clusterpilot")
        } else if installed {
            Path::new(LISTENER_RELEASE).join("clusterpilot-node")
        } else {
            Path::new(RELEASE).join("clusterpilot-node")
        };
        active(unit, &expected).await?;
    }
    check_device(role, false).await
}

async fn restart_listener(role: &str, installed: bool) -> io::Result<Value> {
    let _ = command(&["systemctl", "daemon-reload"], 20).await?;
    let unit = node(role)?.unit;
    let _ = call("systemctl", &["restart", unit], 30).await?;
    sleep(Duration::from_secs(1)).await;
    verify_listener(role, installed).await
}

async fn rollback_listener(role: &str) -> io::Result<()> {
    scope_limit(role, false, LISTENER_LABEL).await?;
    let path = listener_override(role)?;
    match path.symlink_metadata() {
        Ok(_) => {
            require(protected(&path)? == listener_desired(role)?)?;
            fs::remove_file(&path)?;
            File::open(path.parent().ok_or_else(invalid)?)?.sync_all()?;
            let _ = restart_listener(role, false).await?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let _ = verify_listener(role, false).await?;
        }
        Err(error) => return Err(error),
    }
    stop_listener_timer(role).await
}

async fn execute_listener(role: &str, action: &str) -> io::Result<()> {
    require(
        matches!(role, "B" | "C")
            && rustix::process::geteuid().is_root()
            && std::env::current_exe()?.parent() == Some(Path::new(LISTENER_RELEASE)),
    )?;
    restrict();
    let mut releases = vec![PathBuf::from(LISTENER_RELEASE), base(), PathBuf::from(R4)];
    if role == "B" {
        releases.push(PathBuf::from(R6));
        releases.push(PathBuf::from(R1));
    }
    for release in releases {
        verify_release_directory(&release).await?;
    }
    // Serialize both r7 device updates and r8 listener changes on the same
    // directory lock because both operations edit the same systemd units.
    let _lock = lock(&base())?;
    match action {
        "prepare" => {
            let _ = verify_listener(role, false).await?;
            scope_limit(role, false, LISTENER_LABEL).await?;
        }
        "activate" => {
            let _ = verify_listener(role, false).await?;
            scope_limit(role, false, LISTENER_LABEL).await?;
            let path = listener_override(role)?;
            require(!path.exists())?;
            arm_listener(role).await?;
            let activated = async {
                put(&path, &listener_desired(role)?, 0o644, 0)?;
                let _ = restart_listener(role, true).await?;
                Ok::<(), io::Error>(())
            }
            .await;
            if let Err(error) = activated {
                rollback_listener(role).await?;
                return Err(error);
            }
        }
        "rollback" => rollback_listener(role).await?,
        "verify" | "confirm" => {
            let report = verify_listener(role, true).await?;
            if action == "confirm" {
                let timer_unit = format!(
                    "clusterpilot-restore-listener-{}.timer",
                    role.to_ascii_lowercase()
                );
                let _ = call("systemctl", &["is-active", &timer_unit], 8).await?;
                let _ = call("systemctl", &["stop", &timer_unit], 15).await?;
            }
            println!("{}", serde_json::to_string(&report)?);
        }
        _ => return Err(invalid()),
    }
    println!("{role} {action} ok");
    Ok(())
}

pub async fn device_release(args: &[String]) -> io::Result<()> {
    let [role, action] = args else {
        return Err(invalid());
    };
    require(matches!(role.as_str(), "A" | "B" | "C"))?;
    require(matches!(
        action.as_str(),
        "prepare"
            | "init"
            | "issue"
            | "enable"
            | "export"
            | "apply"
            | "stage"
            | "activate"
            | "rollback"
            | "verify"
            | "confirm"
    ))?;
    execute(role, action).await
}

pub async fn listener_release(args: &[String]) -> io::Result<()> {
    let [role, action] = args else {
        return Err(invalid());
    };
    require(matches!(role.as_str(), "B" | "C"))?;
    require(matches!(
        action.as_str(),
        "prepare" | "activate" | "rollback" | "verify" | "confirm"
    ))?;
    execute_listener(role, action).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old_a() -> Value {
        json!({
            "read_windows":[scope_value()],
            "nodes":{"B":{},"C":{},"Mac":{}},
            "other":"preserved"
        })
    }

    fn old_member(role: &str) -> Value {
        let version = if role == "B" { 1 } else { 2 };
        let mut callers = vec![json!({
            "source":"A","agent":"controller","token_file":"/service/token",
            "read_hostname":true,"read_resources":true
        })];
        if role == "C" {
            callers.push(json!({
                "source":"B","agent":"observer","token_file":"/service/token",
                "read_window_key":"pin","read_hostname":true,"read_resources":true,
                "require_deadline":true
            }));
        }
        json!({
            "node":role,
            "version":version,
            "listen":if role == "B" { "10.99.0.2:7411" } else { "10.99.0.3:7411" },
            "audit_file":format!("/var/lib/{}/audit.jsonl",node(role).unwrap().account),
            "callers":callers,
            "extra":"preserved"
        })
    }

    fn source() -> Value {
        json!({
            "source":"B",
            "agents":{"observer":{"nodes":["C"],"resource_nodes":["C"]}},
            "nodes":{"C":{
                "endpoint":"https://c.internal:7411",
                "private_ip":"10.99.0.3",
                "agent_token_files":{"observer":"/token"},
                "ca_file":"/ca.pem"
            }}
        })
    }

    fn test_key() -> String {
        base64::engine::general_purpose::STANDARD.encode([7_u8; 32])
    }

    #[test]
    fn controller_plan_only_adds_the_approved_read_scope() {
        let original = old_a();
        let plan = config_plan("A", &original, None, None).unwrap();
        let updated = &plan[&settings_path()];
        assert_eq!(original["read_windows"], json!([scope_value()]));
        assert_eq!(updated["read_windows"][0]["version"], 3);
        assert_eq!(updated["device_roster"]["recipients"], json!(["C", "B"]));
        assert_eq!(updated["other"], "preserved");
    }

    #[test]
    fn member_plans_keep_original_callers_and_build_a_higher_a_only_recovery() {
        let key = test_key();
        for role in ["B", "C"] {
            let source = source();
            let plan = config_plan(
                role,
                &old_member(role),
                Some(&key),
                (role == "B").then_some(&source),
            )
            .unwrap();
            let current = &plan[&settings_path()];
            let recovery = &plan[&recovery_path()];
            assert_eq!(current["version"], if role == "B" { 2 } else { 3 });
            assert_eq!(
                current["callers"].as_array().unwrap().len(),
                if role == "B" { 1 } else { 2 }
            );
            assert_eq!(recovery["version"], if role == "B" { 3 } else { 4 });
            assert_eq!(recovery["callers"].as_array().unwrap().len(), 1);
            assert_eq!(recovery["callers"][0]["source"], "A");
            if role == "B" {
                assert_eq!(current["device_client"]["remote"], "10.99.0.3:7411");
                assert_eq!(
                    plan[&source_path()]["nodes"]["C"]["private_ip"],
                    "127.0.0.1"
                );
            } else {
                assert_eq!(current["device_reads"]["source"], "B");
                assert_eq!(current["device_reads"]["authority"], key);
            }
        }
    }

    #[test]
    fn controller_requires_the_exact_previously_approved_scope() {
        let mut old = old_a();
        old["read_windows"][0]["version"] = json!(3);
        assert!(config_plan("A", &old, None, None).is_err());
        old = old_a();
        old["read_windows"]
            .as_array_mut()
            .unwrap()
            .push(scope_value());
        assert!(config_plan("A", &old, None, None).is_err());
    }

    #[test]
    fn member_plan_rejects_broadened_or_malformed_inputs() {
        let key = test_key();
        let mut b = old_member("B");
        b["callers"][0]["read_resources"] = json!(false);
        assert!(config_plan("B", &b, Some(&key), Some(&source())).is_err());
        let mut c = old_member("C");
        c["callers"][1]["require_deadline"] = json!(false);
        assert!(config_plan("C", &c, Some(&key), None).is_err());
        let mut src = source();
        src["agents"]["observer"]["nodes"] = json!(["C", "B"]);
        assert!(config_plan("B", &old_member("B"), Some(&key), Some(&src)).is_err());
    }

    #[test]
    fn endpoint_and_private_addresses_are_checked_before_rewriting() {
        let key = test_key();
        let mut src = source();
        src["nodes"]["C"]["endpoint"] = json!("https://c.internal/path:7411");
        assert!(config_plan("B", &old_member("B"), Some(&key), Some(&src)).is_err());
        let mut node = old_member("B");
        node["listen"] = json!("203.0.113.4:7411");
        assert!(config_plan("B", &node, Some(&key), Some(&source())).is_err());
    }

    #[test]
    fn systemd_commands_keep_the_expected_role_boundaries() {
        assert!(unit_line("B", PEER, false).unwrap().contains("source.json"));
        assert!(
            unit_line("B", NODES[1].unit, true)
                .unwrap()
                .contains("management.json")
        );
        assert!(
            unit_line("C", NODES[2].unit, true)
                .unwrap()
                .contains("clusterpilot-node")
        );
        assert!(
            managed("B", true)
                .unwrap()
                .keys()
                .all(|p| !p.ends_with(LABEL) || !p.to_string_lossy().contains(PEER))
        );
    }

    #[tokio::test]
    async fn listener_override_uses_r8_for_code_and_r7_for_policy() {
        let desired = String::from_utf8(listener_desired("C").unwrap()).unwrap();
        assert!(desired.contains(LISTENER_RELEASE));
        assert!(desired.contains("clusterpilot-node"));
        assert!(desired.contains(&format!("{RELEASE}/settings.json")));
        assert_eq!(
            listener_override("C")
                .unwrap()
                .file_name()
                .and_then(|name| name.to_str()),
            Some(LISTENER_LABEL)
        );
        assert!(
            listener_release(&["A".into(), "verify".into()])
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn child_stdin_is_delivered_before_waiting_for_bounded_output() {
        let output = child("cat", &[], b"approved public roster\n", 5)
            .await
            .unwrap();
        assert_eq!(output, b"approved public roster\n");
    }
}
