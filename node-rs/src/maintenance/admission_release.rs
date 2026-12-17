//! Install and roll back the narrowly scoped admission source and publisher.
//!
//! This replaces the Python release helper used by the historical web6
//! admission rollout. It only manages the named services and drop-in. It does
//! not edit the EasyTier member database, business grants, or signing history.
use super::{run as run_command, *};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::Ipv4Addr,
    os::unix::fs::DirBuilderExt,
    time::SystemTime,
};

const BASE: &str = "/opt/clusterpilot-admission";
const SYSTEM: &str = "/etc/systemd/system";
const SOURCE: &str = "clusterpilot-admission-source.service";
const MONITOR: &str = "clusterpilot-admission-monitor.service";
const PUBLISHER: &str = "clusterpilot-admission-publisher.service";
const LINKS: &str = "/opt/clusterpilot-links";
const BACKUP: &str = "clusterpilot-protect-admission-";
const GENERIC: &str = "clusterpilot-links.service";
const DROPIN_RELATIVE: &str = "clusterpilot-links.service.d/80-clusterpilot-observation.conf";
const STATE: &str = "/var/lib/clusterpilot-admission-monitor";
const CONTROL: &str = "/opt/clusterpilot-admission/clusterpilot-admission-monitor";
const CORE: &str = "/opt/clusterpilot/bin/easytier-core";
const CLI: &str = "/opt/clusterpilot/bin/easytier-cli";
const STANDBY: &str = "/opt/clusterpilot-standby/endpoints.json";
const NETWORK_ENV: &str = "/etc/clusterpilot/easytier.env";
const NETWORK_NAME: &str = "ET_NETWORK_NAME";
const NETWORK_SECRET: &str = "ET_NETWORK_SECRET";
const EXPECTED_CORE: &str = "35b854e0c5853c02733870488c977200f6aa06d09c08d5dc7f9f9e150e7be8d5";
const EXPECTED_PEERS: [&str; 5] = [
    "",
    "10.247.63.1",
    "10.247.63.2",
    "10.247.63.3",
    "10.247.63.10",
];

const A_FILES: &[&str] = &[
    "clusterpilot-admission-guard",
    "clusterpilot-admission-maintenance",
    "clusterpilot-admission-monitor",
    "clusterpilot-links",
    "clusterpilot-membership",
    "clusterpilot-admission-monitor.service",
    "clusterpilot-admission-publisher.service.in",
];
const B_FILES: &[&str] = &[
    "clusterpilot-admission-maintenance",
    "clusterpilot-admission-source",
    "clusterpilot-links",
    "clusterpilot-admission-source.service",
];

#[derive(Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Endpoints {
    role: String,
    primary: Ipv4Addr,
    relay: Ipv4Addr,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct PublisherConfig {
    core: String,
    verifier: String,
    network: String,
    ip: Ipv4Addr,
    rpc: u16,
    relay: Ipv4Addr,
    port: u16,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    observed_unix: i64,
    members: Vec<crate::membership::Member>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "review admission release state")
}

fn require(valid: bool) -> io::Result<()> {
    if valid { Ok(()) } else { Err(invalid()) }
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

fn regular(path: &Path, mode: Option<u32>) -> io::Result<Vec<u8>> {
    let meta = path.symlink_metadata()?;
    require(
        meta.is_file()
            && !meta.file_type().is_symlink()
            && meta.uid() == 0
            && meta.nlink() == 1
            && meta.mode() & 0o022 == 0
            && mode.is_none_or(|expected| meta.mode() & 0o777 == expected)
            && path.canonicalize()? == path,
    )?;
    read(path, 1 << 20)
}

fn package_files(role: &str) -> io::Result<&'static [&'static str]> {
    match role {
        "A" => Ok(A_FILES),
        "B" => Ok(B_FILES),
        _ => Err(invalid()),
    }
}

fn verify_package(role: &str) -> io::Result<()> {
    let base = Path::new(BASE);
    directory(base)?;
    let executable = std::env::current_exe()?.canonicalize()?;
    require(executable == base.join("clusterpilot-admission-maintenance"))?;
    let expected = package_files(role)?
        .iter()
        .copied()
        .chain(["SHA256SUMS"])
        .collect::<BTreeSet<_>>();
    let mut actual = BTreeSet::new();
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        let name = entry.file_name().into_string().map_err(|_| invalid())?;
        actual.insert(name);
    }
    require(actual == expected.into_iter().map(str::to_owned).collect())?;

    let manifest = String::from_utf8(regular(&base.join("SHA256SUMS"), Some(0o644))?)
        .map_err(|_| invalid())?;
    let files = package_files(role)?;
    let mut seen = BTreeSet::new();
    for line in manifest.lines() {
        let (digest, name) = line.split_once("  ").ok_or_else(invalid)?;
        require(
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
                && files.contains(&name),
        )?;
        require(seen.insert(name.to_owned()))?;
        let path = base.join(name);
        let mode = if name.ends_with(".service") || name.ends_with(".in") {
            0o644
        } else {
            0o755
        };
        let contents = regular(&path, Some(mode))?;
        require(contents.len() <= 256 << 20 && sha(&contents) == digest)?;
    }
    require(seen.len() == files.len())?;
    Ok(())
}

fn dropin_path() -> PathBuf {
    Path::new(SYSTEM).join(DROPIN_RELATIVE)
}

fn override_bytes() -> Vec<u8> {
    format!(
        "[Service]\nExecStart=\nExecStart={LINKS}/clusterpilot-links serve {LINKS}/easytier-cli\n"
    )
    .into_bytes()
}

fn install_exclusive(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)?;
    file.write_all(bytes)?;
    file.set_permissions(fs::Permissions::from_mode(mode))?;
    file.sync_all()?;
    File::open(path.parent().ok_or_else(invalid)?)?.sync_all()
}

async fn command(
    program: &str,
    args: &[&str],
    input: &[u8],
    timeout_secs: u64,
) -> io::Result<Vec<u8>> {
    run_command(Path::new(program), args, input, timeout_secs).await
}

async fn systemctl(args: &[&str]) -> io::Result<Vec<u8>> {
    command("/usr/bin/systemctl", args, b"", 40).await
}

async fn safety(role: &str) -> io::Result<()> {
    let timer = format!("{BACKUP}{}", role.to_lowercase());
    let exe = "/opt/clusterpilot-admission/clusterpilot-admission-maintenance";
    command(
        "/usr/bin/systemd-run",
        &[
            "--quiet",
            "--collect",
            "--on-active=12m",
            "--timer-property=AccuracySec=1s",
            &format!("--unit={timer}"),
            exe,
            role,
            "rollback",
        ],
        b"",
        30,
    )
    .await?;
    systemctl(&["is-active", &format!("{timer}.timer")]).await?;
    Ok(())
}

async fn confirm_timer(role: &str) -> io::Result<()> {
    let timer = format!("{BACKUP}{}.timer", role.to_lowercase());
    systemctl(&["is-active", &timer]).await?;
    systemctl(&["stop", &timer]).await?;
    println!("confirmed {role}");
    Ok(())
}

fn current_role() -> io::Result<String> {
    let data = regular(Path::new(STANDBY), Some(0o600))?;
    let endpoints: Endpoints = serde_json::from_slice(&data).map_err(|_| invalid())?;
    require(
        endpoints.primary != endpoints.relay
            && endpoints.primary.is_private()
            && globally_routable(endpoints.relay),
    )?;
    Ok(endpoints.role)
}

fn globally_routable(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a == 10
        || (a == 100 && (64..=127).contains(&b))
        || a == 127
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 0 && c == 2)
        || (a == 192 && b == 88 && c == 99)
        || (a == 192 && b == 168)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || a >= 224)
}

fn network_config() -> io::Result<String> {
    let raw = regular(Path::new(NETWORK_ENV), Some(0o600))?;
    let text = std::str::from_utf8(&raw).map_err(|_| invalid())?;
    let mut values = BTreeMap::new();
    for line in text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let (key, value) = line.split_once('=').ok_or_else(invalid)?;
        require(!value.is_empty() && values.insert(key, value).is_none())?;
    }
    require(
        values.len() == 2
            && values.contains_key(NETWORK_NAME)
            && values.contains_key(NETWORK_SECRET),
    )?;
    let network = values[NETWORK_NAME];
    require(
        !network.is_empty()
            && network.len() <= 128
            && network
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte)),
    )?;
    Ok(network.to_owned())
}

async fn config_a() -> io::Result<PublisherConfig> {
    let network = network_config()?;
    require(sha(&regular(Path::new(CORE), Some(0o755))?) == EXPECTED_CORE)?;
    let peers = command(
        CLI,
        &["-p", "127.0.0.1:15888", "-o", "json", "peer"],
        b"",
        10,
    )
    .await?;
    let peers: Vec<serde_json::Value> = serde_json::from_slice(&peers).map_err(|_| invalid())?;
    let mut addresses = peers
        .iter()
        .map(|peer| {
            peer.get("ipv4")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(invalid)
        })
        .collect::<io::Result<Vec<_>>>()?;
    addresses.sort_unstable();
    let mut expected = EXPECTED_PEERS.to_vec();
    expected.sort_unstable();
    require(addresses == expected)?;
    let listeners = command("/usr/bin/ss", &["-ltnH", "sport = :17461"], b"", 10).await?;
    require(listeners.is_empty())?;
    let standby: Endpoints = serde_json::from_slice(&regular(Path::new(STANDBY), Some(0o600))?)
        .map_err(|_| invalid())?;
    require(standby.role == "A" && globally_routable(standby.relay))?;
    let synchronized = command(
        "/usr/bin/timedatectl",
        &["show", "-p", "NTPSynchronized", "--value"],
        b"",
        10,
    )
    .await?;
    require(synchronized.trim_ascii() == b"yes")?;
    Ok(PublisherConfig {
        core: CORE.into(),
        verifier: format!("{BASE}/clusterpilot-membership"),
        network,
        ip: Ipv4Addr::new(10, 247, 63, 250),
        rpc: 17461,
        relay: standby.relay,
        port: 21776,
    })
}

async fn start_b(action: &str) -> io::Result<()> {
    let dropin = dropin_path();
    let unit = Path::new(SYSTEM).join(SOURCE);
    match action {
        "prepare" => {
            require(
                !dropin.exists() && !dropin.is_symlink() && !unit.exists() && !unit.is_symlink(),
            )?;
            systemctl(&["is-active", GENERIC]).await?;
            command(
                &format!("{BASE}/clusterpilot-admission-source"),
                &["check"],
                b"",
                20,
            )
            .await?;
            let parent = dropin.parent().ok_or_else(invalid)?;
            if parent.symlink_metadata().is_err() {
                fs::create_dir(parent)?;
                fs::set_permissions(parent, fs::Permissions::from_mode(0o755))?;
            }
            directory(parent)?;
            install_exclusive(
                &unit,
                &regular(&Path::new(BASE).join(SOURCE), Some(0o644))?,
                0o644,
            )?;
            systemctl(&["daemon-reload"]).await?;
            println!("B admission source staged");
        }
        "activate" => {
            safety("B").await?;
            systemctl(&["enable", "--now", SOURCE]).await?;
            install_exclusive(&dropin, &override_bytes(), 0o644)?;
            systemctl(&["daemon-reload"]).await?;
            systemctl(&["restart", GENERIC]).await?;
            println!("B admission source activated");
        }
        "verify" | "confirm" => {
            systemctl(&["is-active", SOURCE]).await?;
            systemctl(&["is-active", GENERIC]).await?;
            require(regular(&dropin, Some(0o644))? == override_bytes())?;
            let marker = Path::new("/run/clusterpilot-admission-source/commitment");
            let metadata = marker.symlink_metadata()?;
            require(
                metadata.is_file()
                    && !metadata.file_type().is_symlink()
                    && SystemTime::now()
                        .duration_since(metadata.modified()?)
                        .is_ok_and(|age| age < Duration::from_secs(45)),
            )?;
            let stored = read(marker, 64)?;
            let fresh = command(
                &format!("{BASE}/clusterpilot-admission-source"),
                &["commitment"],
                b"",
                20,
            )
            .await?;
            require(stored == fresh.trim_ascii())?;
            if action == "confirm" {
                confirm_timer("B").await?;
            }
            println!("B admission source verified");
        }
        _ => return Err(invalid()),
    }
    Ok(())
}

async fn start_a(action: &str) -> io::Result<()> {
    let state = Path::new(STATE);
    let monitor_unit = Path::new(SYSTEM).join(MONITOR);
    let publisher_unit = Path::new(SYSTEM).join(PUBLISHER);
    match action {
        "prepare" => {
            let config = config_a().await?;
            for path in [
                &monitor_unit,
                &publisher_unit,
                state,
                Path::new("/var/lib/clusterpilot-admission-publisher"),
                Path::new("/var/lib/private/clusterpilot-admission-publisher"),
            ] {
                require(!path.exists() && !path.is_symlink())?;
            }
            let mut raw = vec![];
            io::stdin().take(8193).read_to_end(&mut raw)?;
            require(raw.len() <= 8192)?;
            let snapshot: Snapshot = serde_json::from_slice(&raw).map_err(|_| invalid())?;
            require(snapshot.members.len() == 2)?;
            let received = serde_json::to_value(&snapshot)?;
            require(received["members"].as_array().is_some_and(|members| {
                members.iter().all(|m| {
                    m.as_object().is_some_and(|o| {
                        o.len() == 4
                            && o.contains_key("id")
                            && o.contains_key("pubkey")
                            && o.contains_key("created_at_unix")
                            && o.contains_key("expiry_unix")
                    })
                })
            }))?;
            let parent = state.parent().ok_or_else(invalid)?;
            directory(parent)?;
            let mut builder = fs::DirBuilder::new();
            builder.mode(0o700);
            builder.create(state)?;
            command(
                CONTROL,
                &["initialize", &config.network],
                &serde_json::to_vec(&snapshot)?,
                40,
            )
            .await?;
            atomic(
                &state.join("publisher.json"),
                &serde_json::to_vec(&config)?,
                0o600,
            )?;
            atomic(
                &state.join("identity.env"),
                format!(
                    "ET_LOCAL_PRIVATE_KEY={}\n",
                    STANDARD.encode(random::<32>()?)
                )
                .as_bytes(),
                0o600,
            )?;
            let monitor = regular(&Path::new(BASE).join(MONITOR), Some(0o644))?;
            let publisher = String::from_utf8(regular(
                &Path::new(BASE).join("clusterpilot-admission-publisher.service.in"),
                Some(0o644),
            )?)
            .map_err(|_| invalid())?
            .replace("@RELAY@", &config.relay.to_string());
            install_exclusive(&monitor_unit, &monitor, 0o644)?;
            install_exclusive(&publisher_unit, publisher.as_bytes(), 0o644)?;
            systemctl(&["daemon-reload"]).await?;
            println!("A admission publisher staged");
        }
        "activate" => {
            command(CONTROL, &["preflight"], b"", 30).await?;
            let current: PublisherConfig =
                serde_json::from_slice(&read(&state.join("publisher.json"), 8192)?)
                    .map_err(|_| invalid())?;
            require(config_a().await? == current)?;
            safety("A").await?;
            systemctl(&["enable", "--now", MONITOR]).await?;
            println!("A admission monitor activated");
        }
        "verify" | "confirm" => {
            systemctl(&["is-active", MONITOR]).await?;
            systemctl(&["is-active", PUBLISHER]).await?;
            let status = command(CONTROL, &["verify"], b"", 30).await?;
            let data: serde_json::Value = serde_json::from_slice(&status).map_err(|_| invalid())?;
            require(data["version"].as_u64().is_some_and(|v| v > 0))?;
            require(data["members"].as_u64() == Some(2))?;
            if action == "confirm" {
                confirm_timer("A").await?;
            }
            println!(
                "verified publisher generation {} members {}",
                data["version"], data["members"]
            );
        }
        _ => return Err(invalid()),
    }
    Ok(())
}

async fn rollback(role: &str) -> io::Result<()> {
    if role == "B" {
        systemctl(&["disable", "--now", SOURCE]).await?;
        let dropin = dropin_path();
        if dropin.symlink_metadata().is_ok() {
            require(regular(&dropin, Some(0o644))? == override_bytes())?;
            fs::remove_file(&dropin)?;
            File::open(dropin.parent().ok_or_else(invalid)?)?.sync_all()?;
            systemctl(&["daemon-reload"]).await?;
            systemctl(&["restart", GENERIC]).await?;
        }
    } else {
        systemctl(&["disable", "--now", MONITOR]).await?;
        systemctl(&["stop", PUBLISHER]).await?;
    }
    println!("{role} admission release rolled back");
    Ok(())
}

pub async fn run(args: &[String]) -> io::Result<()> {
    if !root() || args.len() != 2 || !matches!(args[0].as_str(), "A" | "B") {
        return Err(invalid());
    }
    restrict();
    let role = args[0].as_str();
    let action = args[1].as_str();
    verify_package(role)?;
    require(current_role()? == role)?;
    if action == "rollback" {
        rollback(role).await?;
        return Ok(());
    }
    if !matches!(action, "prepare" | "activate" | "verify" | "confirm") {
        return Err(invalid());
    }
    if role == "A" {
        start_a(action).await
    } else {
        start_b(action).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_packages_have_an_exact_rust_runtime_allowlist() {
        assert!(A_FILES.contains(&"clusterpilot-admission-maintenance"));
        assert!(B_FILES.contains(&"clusterpilot-admission-maintenance"));
        assert!(
            !A_FILES
                .iter()
                .chain(B_FILES)
                .any(|name| name.ends_with(".py"))
        );
        assert!(!A_FILES.contains(&"clusterpilot-admission-source"));
        assert!(!B_FILES.contains(&"clusterpilot-admission-monitor"));
    }

    #[test]
    fn observation_override_changes_only_the_declared_links_unit() {
        assert_eq!(
            String::from_utf8(override_bytes()).unwrap(),
            "[Service]\nExecStart=\nExecStart=/opt/clusterpilot-links/clusterpilot-links serve /opt/clusterpilot-links/easytier-cli\n"
        );
        assert_eq!(
            DROPIN_RELATIVE,
            "clusterpilot-links.service.d/80-clusterpilot-observation.conf"
        );
    }

    #[test]
    fn endpoint_role_and_global_relay_checks_are_explicit() {
        let a: Endpoints =
            serde_json::from_str(r#"{"role":"A","primary":"10.0.0.1","relay":"9.9.9.9"}"#).unwrap();
        assert_eq!(a.role, "A");
        assert!(globally_routable(a.relay));
        for ip in [
            Ipv4Addr::new(10, 0, 0, 1),
            Ipv4Addr::new(127, 0, 0, 1),
            Ipv4Addr::new(192, 168, 1, 1),
            Ipv4Addr::new(203, 0, 113, 5),
            Ipv4Addr::new(224, 0, 0, 1),
        ] {
            assert!(!globally_routable(ip), "{ip}");
        }
        assert!(
            serde_json::from_str::<Endpoints>(
                r#"{"role":"A","primary":"10.0.0.1","relay":"1.1.1.1","extra":true}"#
            )
            .is_err()
        );
    }

    #[test]
    fn network_file_parser_rejects_duplicate_and_unexpected_settings() {
        let valid = format!("{NETWORK_NAME}=safe-network\n{NETWORK_SECRET}=secret\n");
        let invalid_raw =
            format!("{NETWORK_NAME}=one\n{NETWORK_NAME}=two\n{NETWORK_SECRET}=secret\n");
        let parse = |raw: &str| -> io::Result<String> {
            let mut values = BTreeMap::new();
            for line in raw.lines() {
                let (k, v) = line.split_once('=').ok_or_else(invalid)?;
                require(!v.is_empty() && values.insert(k, v).is_none())?;
            }
            require(
                values.len() == 2
                    && values.contains_key(NETWORK_NAME)
                    && values.contains_key(NETWORK_SECRET),
            )?;
            Ok(values[NETWORK_NAME].to_owned())
        };
        assert_eq!(parse(&valid).unwrap(), "safe-network");
        assert!(parse(&invalid_raw).is_err());
        assert!(parse(&format!("{NETWORK_NAME}=x\n{NETWORK_SECRET}=s\nOTHER=x\n")).is_err());
    }

    #[test]
    fn fixed_network_details_match_the_approved_transition() {
        assert_eq!(EXPECTED_CORE.len(), 64);
        assert_eq!(EXPECTED_PEERS.len(), 5);
        assert_eq!(BACKUP, "clusterpilot-protect-admission-");
        assert_eq!(BASE, "/opt/clusterpilot-admission");
    }
}
