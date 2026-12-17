//! Root-only installer for one owner-approved member bundle.
//!
//! A short SSH forced-command wrapper receives and unpacks the digest-pinned
//! archive. This executable performs the host changes and verifies the
//! manifest before installing any service or configuration file.
use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt},
};
use tokio::process::Command;

const BASE: &str = "/opt/clusterpilot-member";
const CONFIG: &str = "/etc/clusterpilot-member";
const STATE: &str = "/var/lib/clusterpilot-bootstrap";
const UNITS: &str = "/etc/systemd/system";
const MESH_UNIT: &str = "clusterpilot-member-mesh.service";
const NODE_UNIT: &str = "clusterpilot-member-node.service";
const MAX_FILE: u64 = 256 << 20;
const FILES: &[&str] = &[
    "clusterpilot-bootstrap-install",
    "clusterpilot-member-mesh.service",
    "clusterpilot-member-node.service",
    "clusterpilot-node",
    "credential.env",
    "easytier-core",
    "filter.nft",
    "mesh.toml",
    "node.token",
    "settings.json",
    "tls.key",
    "tls.pem",
];

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "untrusted bootstrap package or host state",
    )
}

fn require(ok: bool) -> io::Result<()> {
    if ok { Ok(()) } else { Err(invalid()) }
}

fn root_file(path: &Path) -> io::Result<Vec<u8>> {
    let meta = path.symlink_metadata()?;
    require(
        meta.is_file()
            && !meta.file_type().is_symlink()
            && meta.uid() == rustix::process::geteuid().as_raw()
            && meta.nlink() == 1
            && meta.mode() & 0o022 == 0
            && path.canonicalize()? == path,
    )?;
    read(path, MAX_FILE)
}

fn package(dir: &Path, executable: &Path) -> io::Result<BTreeMap<String, Vec<u8>>> {
    require(dir.is_absolute() && dir.canonicalize()? == dir)?;
    let exe = executable.canonicalize()?;
    let exe_meta = executable.symlink_metadata()?;
    require(
        exe == executable
            && exe.parent() == Some(dir)
            && exe_meta.is_file()
            && !exe_meta.file_type().is_symlink()
            && exe_meta.mode() & 0o111 != 0,
    )?;
    let mut actual = BTreeSet::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().into_string().map_err(|_| invalid())?;
        actual.insert(name);
    }
    let expected = FILES
        .iter()
        .copied()
        .chain(["SHA256SUMS"])
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    require(actual == expected)?;

    let manifest = String::from_utf8(root_file(&dir.join("SHA256SUMS"))?).map_err(|_| invalid())?;
    let mut checks = BTreeMap::new();
    for line in manifest.lines() {
        let (digest, name) = line.split_once("  ").ok_or_else(invalid)?;
        require(
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                && FILES.contains(&name),
        )?;
        require(checks.insert(name.to_owned(), digest.to_owned()).is_none())?;
    }
    require(checks.len() == FILES.len())?;
    let mut files = BTreeMap::new();
    for name in FILES {
        let path = dir.join(name);
        let data = root_file(&path)?;
        require(sha(&data) == checks[*name])?;
        if name.ends_with("service")
            || name.ends_with(".json")
            || name.ends_with(".toml")
            || name.ends_with(".nft")
            || name.ends_with(".env")
            || name.ends_with(".pem")
            || name.ends_with(".key")
            || name.ends_with(".token")
        {
            require(std::str::from_utf8(&data).is_ok())?;
        }
        files.insert((*name).to_owned(), data);
    }
    let settings: Value = serde_json::from_slice(&files["settings.json"])?;
    let listen = settings["listen"].as_str().ok_or_else(invalid)?;
    require(listen.ends_with(":7411"))?;
    let start = b"ExecStart=/opt/clusterpilot-member/clusterpilot-node ";
    require(
        files["clusterpilot-member-node.service"]
            .windows(start.len())
            .any(|window| window == start),
    )?;
    Ok(files)
}

fn absent(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error),
    }
}

fn directory(path: &Path, mode: u32, gid: u32) -> io::Result<()> {
    match path.symlink_metadata() {
        Ok(meta) => require(
            meta.is_dir()
                && !meta.file_type().is_symlink()
                && meta.uid() == 0
                && meta.gid() == gid
                && meta.mode() & 0o777 == mode
                && path.canonicalize()? == path,
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(false).mode(mode);
            builder.create(path)?;
            let dir = File::open(path)?;
            rustix::fs::fchown(&dir, None, Some(rustix::process::Gid::from_raw(gid)))?;
            dir.set_permissions(fs::Permissions::from_mode(mode))?;
            dir.sync_all()?;
            require(path.canonicalize()? == path)
        }
        Err(error) => Err(error),
    }
}

fn account() -> io::Result<Option<(u32, u32)>> {
    let raw = fs::read_to_string("/etc/passwd")?;
    let mut rows = raw.lines().filter_map(|line| {
        let fields = line.split(':').collect::<Vec<_>>();
        (fields.len() >= 7 && fields[0] == "cp-member-node").then_some(fields)
    });
    let Some(row) = rows.next() else {
        return Ok(None);
    };
    require(rows.next().is_none() && row[6] == "/usr/sbin/nologin")?;
    let uid = row[2].parse().map_err(|_| invalid())?;
    let gid = row[3].parse().map_err(|_| invalid())?;
    require(uid != 0 && gid != 0)?;
    Ok(Some((uid, gid)))
}

fn create_account() -> io::Result<(u32, u32)> {
    if let Some(value) = account()? {
        return Ok(value);
    }
    command_sync(&[
        "useradd",
        "--system",
        "--user-group",
        "--no-create-home",
        "--shell",
        "/usr/sbin/nologin",
        "cp-member-node",
    ])?;
    account()?.ok_or_else(invalid)
}

fn install_file(path: &Path, data: &[u8], mode: u32, uid: u32, gid: u32) -> io::Result<()> {
    match path.symlink_metadata() {
        Ok(meta) => require(
            meta.is_file()
                && !meta.file_type().is_symlink()
                && meta.nlink() == 1
                && meta.uid() == uid
                && meta.gid() == gid
                && meta.mode() & 0o777 == mode
                && fs::read(path)? == data,
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(mode)
                .open(path)?;
            file.write_all(data)?;
            rustix::fs::fchown(
                &file,
                Some(rustix::process::Uid::from_raw(uid)),
                Some(rustix::process::Gid::from_raw(gid)),
            )?;
            file.set_permissions(fs::Permissions::from_mode(mode))?;
            file.sync_all()?;
            File::open(path.parent().ok_or_else(invalid)?)?.sync_all()
        }
        Err(error) => Err(error),
    }
}

fn command_path(program: &str) -> io::Result<PathBuf> {
    for dir in ["/usr/sbin", "/usr/bin", "/sbin", "/bin"] {
        let path = Path::new(dir).join(program);
        if path.is_file() && fs::metadata(&path)?.mode() & 0o111 != 0 {
            return Ok(path);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "required system tool missing",
    ))
}

fn command_sync(args: &[&str]) -> io::Result<Vec<u8>> {
    let (program, rest) = args.split_first().ok_or_else(invalid)?;
    let output = std::process::Command::new(command_path(program)?)
        .args(rest)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LANG", "C")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()?;
    if !output.status.success() || output.stdout.len() > 1 << 20 {
        return Err(invalid());
    }
    Ok(output.stdout)
}

fn marker(path: &Path, digest: &str) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) => {
            require(
                meta.is_file()
                    && !meta.file_type().is_symlink()
                    && meta.uid() == 0
                    && meta.mode() & 0o777 == 0o600
                    && meta.nlink() == 1
                    && fs::read(path)? == format!("{digest}\n").as_bytes(),
            )?;
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn write_marker(path: &Path, digest: &str) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(format!("{digest}\n").as_bytes())?;
    file.sync_all()?;
    File::open(path.parent().ok_or_else(invalid)?)?.sync_all()
}

async fn command(args: &[&str], secs: u64) -> io::Result<Vec<u8>> {
    let (program, rest) = args.split_first().ok_or_else(invalid)?;
    let output = timeout(Duration::from_secs(secs), async {
        Command::new(command_path(program)?)
            .args(rest)
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .env("LANG", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
    })
    .await
    .map_err(|_| invalid())??;
    if !output.status.success() || output.stdout.len() > 1 << 20 {
        return Err(invalid());
    }
    Ok(output.stdout)
}

fn listener_ready(output: &[u8], expected: &str) -> bool {
    String::from_utf8_lossy(output)
        .lines()
        .any(|line| line.split_whitespace().nth(3) == Some(expected))
}

async fn wait_for_listener(expected: &str) -> io::Result<()> {
    for _ in 0..40 {
        if let Ok(output) = command(&["ss", "-Hltn", "sport = :7411"], 5).await
            && listener_ready(&output, expected)
        {
            return Ok(());
        }
        sleep(Duration::from_secs(1)).await;
    }
    Err(invalid())
}

async fn preflight(digest: &str, files: &BTreeMap<String, Vec<u8>>) -> io::Result<()> {
    require(rustix::process::geteuid().is_root())?;
    require(command_sync(&["uname", "-m"])? == b"x86_64\n")?;
    let tun = Path::new("/dev/net/tun").metadata()?;
    require(tun.file_type().is_char_device())?;
    for tool in ["nft", "systemctl", "ip", "getent", "useradd", "ss"] {
        command_path(tool)?;
    }
    let cfg: Value = serde_json::from_slice(&files["settings.json"])?;
    let listen = cfg["listen"].as_str().ok_or_else(invalid)?;
    let ip = listen.strip_suffix(":7411").ok_or_else(invalid)?;
    let address: std::net::Ipv4Addr = ip.parse().map_err(|_| invalid())?;
    require(address.is_private() && !address.is_loopback())?;
    let mesh_identity = b"instance_name = \"clusterpilot\"";
    require(
        files["mesh.toml"]
            .windows(mesh_identity.len())
            .any(|window| window == mesh_identity),
    )?;
    let private_address = format!("ipv4 = \"{ip}/");
    require(
        String::from_utf8_lossy(&files["mesh.toml"]).contains(&private_address)
            && String::from_utf8_lossy(&files["filter.nft"]).contains(ip),
    )?;
    require(!digest.is_empty())?;
    Ok(())
}

async fn run_installed(files: &BTreeMap<String, Vec<u8>>) -> io::Result<()> {
    let (uid, gid) = account()?.ok_or_else(invalid)?;
    directory(Path::new(BASE), 0o755, 0)?;
    directory(Path::new(CONFIG), 0o750, gid)?;
    let installed = [
        (
            "easytier-core",
            Path::new(BASE).join("easytier-core"),
            0o755,
            0,
            0,
        ),
        (
            "clusterpilot-node",
            Path::new(BASE).join("clusterpilot-node"),
            0o755,
            0,
            0,
        ),
        (
            "mesh.toml",
            Path::new(CONFIG).join("mesh.toml"),
            0o600,
            0,
            0,
        ),
        (
            "filter.nft",
            Path::new(CONFIG).join("filter.nft"),
            0o600,
            0,
            0,
        ),
        (
            "credential.env",
            Path::new(CONFIG).join("credential.env"),
            0o600,
            0,
            0,
        ),
        (
            "settings.json",
            Path::new(CONFIG).join("settings.json"),
            0o640,
            uid,
            gid,
        ),
        (
            "node.token",
            Path::new(CONFIG).join("node.token"),
            0o640,
            uid,
            gid,
        ),
        (
            "tls.key",
            Path::new(CONFIG).join("tls.key"),
            0o640,
            uid,
            gid,
        ),
        (
            "tls.pem",
            Path::new(CONFIG).join("tls.pem"),
            0o640,
            uid,
            gid,
        ),
        (MESH_UNIT, Path::new(UNITS).join(MESH_UNIT), 0o644, 0, 0),
        (NODE_UNIT, Path::new(UNITS).join(NODE_UNIT), 0o644, 0, 0),
    ];
    for (name, path, mode, owner, group) in installed {
        let meta = path.symlink_metadata()?;
        require(
            meta.is_file()
                && !meta.file_type().is_symlink()
                && meta.nlink() == 1
                && meta.uid() == owner
                && meta.gid() == group
                && meta.mode() & 0o777 == mode
                && fs::read(&path)? == files[name],
        )?;
    }
    command(&["systemctl", "start", MESH_UNIT, NODE_UNIT], 30).await?;
    command(&["systemctl", "is-active", MESH_UNIT], 10).await?;
    command(&["systemctl", "is-active", NODE_UNIT], 10).await?;
    let config: Value = serde_json::from_slice(&files["settings.json"])?;
    let expected = config["listen"].as_str().ok_or_else(invalid)?;
    wait_for_listener(expected).await?;
    Ok(())
}

async fn setup(
    digest: &str,
    expected_ip: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> io::Result<()> {
    let cfg: Value = serde_json::from_slice(&files["settings.json"])?;
    require(cfg["listen"] == format!("{expected_ip}:7411"))?;
    preflight(digest, files).await?;

    let state = Path::new(STATE);
    directory(state, 0o700, 0)?;
    let lock = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::DIRECTORY | rustix::fs::OFlags::NOFOLLOW).bits() as i32)
        .open(state)?;
    lock.try_lock().map_err(io::Error::from)?;
    let installed = state.join("installed");
    if marker(&installed, digest)? {
        return run_installed(files).await;
    }
    let started = state.join("started");
    if !marker(&started, digest)? {
        for path in [
            Path::new(BASE),
            Path::new(CONFIG),
            &Path::new(UNITS).join(MESH_UNIT),
            &Path::new(UNITS).join(NODE_UNIT),
        ] {
            require(absent(path)?)?;
        }
        if command(&["ip", "link", "show", "cp-et0"], 5).await.is_ok() {
            return Err(invalid());
        }
        if command(&["nft", "list", "table", "inet", "clusterpilot_member"], 5)
            .await
            .is_ok()
        {
            return Err(invalid());
        }
        write_marker(&started, digest)?;
    }

    let (uid, gid) = create_account()?;
    directory(Path::new(BASE), 0o755, 0)?;
    directory(Path::new(CONFIG), 0o750, gid)?;
    for name in ["easytier-core", "clusterpilot-node"] {
        install_file(&Path::new(BASE).join(name), &files[name], 0o755, 0, 0)?;
    }
    for name in ["mesh.toml", "filter.nft", "credential.env"] {
        install_file(&Path::new(CONFIG).join(name), &files[name], 0o600, 0, 0)?;
    }
    for name in ["settings.json", "node.token", "tls.key", "tls.pem"] {
        install_file(&Path::new(CONFIG).join(name), &files[name], 0o640, uid, gid)?;
    }
    install_file(
        &Path::new(UNITS).join(MESH_UNIT),
        &files[MESH_UNIT],
        0o644,
        0,
        0,
    )?;
    install_file(
        &Path::new(UNITS).join(NODE_UNIT),
        &files[NODE_UNIT],
        0o644,
        0,
        0,
    )?;
    command(&["systemctl", "daemon-reload"], 15).await?;
    command(&["systemctl", "enable", "--now", MESH_UNIT], 30).await?;
    command(&["systemctl", "enable", "--now", NODE_UNIT], 30).await?;
    let listen = format!("{expected_ip}:7411");
    wait_for_listener(&listen).await?;
    write_marker(&installed, digest)?;
    println!("approved member installed and listener verified");
    Ok(())
}

pub async fn install_member(args: &[String]) -> io::Result<()> {
    restrict();
    require(args.len() == 2)?;
    let digest = &args[0];
    require(
        digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
    )?;
    let expected_ip: std::net::Ipv4Addr = args[1].parse().map_err(|_| invalid())?;
    let exe = std::env::current_exe()?;
    let dir = exe.parent().ok_or_else(invalid)?;
    let files = package(dir, &exe)?;
    setup(digest, &expected_ip.to_string(), &files).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn package_dir() -> (tempfile::TempDir, BTreeMap<String, Vec<u8>>) {
        let dir = tempfile::tempdir().unwrap();
        let mut values = BTreeMap::new();
        for name in FILES {
            values.insert(
                (*name).to_owned(),
                format!("payload for {name}").into_bytes(),
            );
        }
        values.insert(
            "settings.json".into(),
            br#"{"listen":"10.20.1.9:7411"}"#.to_vec(),
        );
        values.insert(
            "clusterpilot-member-node.service".into(),
            b"ExecStart=/opt/clusterpilot-member/clusterpilot-node /etc/settings.json\n".to_vec(),
        );
        let mut manifest = String::new();
        for name in FILES {
            manifest.push_str(&format!("{}  {name}\n", sha(&values[*name])));
        }
        for (name, data) in &values {
            let path = dir.path().join(name);
            fs::write(&path, data).unwrap();
            fs::set_permissions(
                &path,
                fs::Permissions::from_mode(if name == "clusterpilot-bootstrap-install" {
                    0o700
                } else {
                    0o600
                }),
            )
            .unwrap();
        }
        fs::write(dir.path().join("SHA256SUMS"), manifest).unwrap();
        (dir, values)
    }

    #[test]
    fn manifest_must_cover_the_exact_runtime_allowlist() {
        let (dir, _) = package_dir();
        let root = dir.path().canonicalize().unwrap();
        let executable = root.join("clusterpilot-bootstrap-install");
        assert!(
            package(&root, &executable).is_ok(),
            "{:?}",
            package(&root, &executable)
        );
        fs::write(dir.path().join("unexpected.py"), b"legacy runtime").unwrap();
        assert!(package(&root, &executable).is_err());
    }

    #[test]
    fn manifest_rejects_content_changes() {
        let (dir, _) = package_dir();
        let root = dir.path().canonicalize().unwrap();
        let executable = root.join("clusterpilot-bootstrap-install");
        assert!(
            package(&root, &executable).is_ok(),
            "{:?}",
            package(&root, &executable)
        );
        fs::write(dir.path().join("mesh.toml"), b"changed").unwrap();
        assert!(package(&root, &executable).is_err());
    }

    #[test]
    fn listener_confirmation_requires_the_exact_bound_address() {
        let output = b"LISTEN 0 128 10.20.1.9:7411 0.0.0.0:*\n";
        assert!(listener_ready(output, "10.20.1.9:7411"));
        assert!(!listener_ready(output, "10.20.1.8:7411"));
        assert!(!listener_ready(
            b"LISTEN 0 128 0.0.0.0:7411 0.0.0.0:*\n",
            "10.20.1.9:7411"
        ));
    }
}
