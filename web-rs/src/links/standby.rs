//! Maintains the explicitly configured independent EasyTier relay connector.
//!
//! This is intentionally a separate executable from `clusterpilot-links`.
//! It only mutates the selected local EasyTier instance's connector list and
//! its own launchd/systemd unit. It never edits the member identity or the
//! primary network configuration.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, Read, Write},
    net::Ipv4Addr,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::{process::Command, time};

const MAC_BASE: &str = "Library/Application Support/ClusterPilotNode";
const LABEL: &str = "org.clusterpilot.standby";
const RESTORE_LABEL: &str = "org.clusterpilot.standby.restore";
const UNIT: &str = "clusterpilot-standby.service";
const RESTORE_TIMER: &str = "clusterpilot-restore-standby";
const LINUX_HOME: &str = "/opt/clusterpilot-standby";
const LINUX_UNIT: &str = "/etc/systemd/system/clusterpilot-standby.service";
const RELAY: &str = "PublicServer_CP-D";
const PORTS: [(&str, u16); 4] = [("A", 15888), ("B", 15888), ("C", 17458), ("Mac", 17459)];
const PHYSICAL: [(&str, &str); 2] = [
    ("B", "tcp://127.0.0.1:27461"),
    ("D", "tcp://127.0.0.1:27462"),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Role {
    A,
    B,
    C,
    Mac,
}

impl Role {
    fn parse(s: &str) -> io::Result<Self> {
        match s {
            "A" => Ok(Self::A),
            "B" => Ok(Self::B),
            "C" => Ok(Self::C),
            "Mac" => Ok(Self::Mac),
            _ => Err(bad()),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::Mac => "Mac",
        }
    }

    fn port(self) -> u16 {
        PORTS
            .iter()
            .find_map(|(role, port)| (*role == self.name()).then_some(*port))
            .unwrap_or(0)
    }

    fn is_mac(self) -> bool {
        self == Self::Mac
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Config {
    role: String,
    primary: String,
    relay: String,
}

#[derive(Debug)]
struct Endpoints {
    original: BTreeSet<String>,
    standby: String,
}

pub(super) fn bad() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "standby operation rejected")
}

pub(super) fn check(ok: bool) -> io::Result<()> {
    if ok { Ok(()) } else { Err(bad()) }
}

pub(super) fn public_ipv4(value: &str) -> io::Result<Ipv4Addr> {
    let ip: Ipv4Addr = value.parse().map_err(|_| bad())?;
    let o = ip.octets();
    let in_net = |network: [u8; 4], prefix: u8| {
        let mask = if prefix == 0 {
            0
        } else {
            u32::MAX << (32 - prefix)
        };
        (u32::from(ip) & mask) == (u32::from(Ipv4Addr::from(network)) & mask)
    };
    let globally_routable = !ip.is_unspecified()
        && !ip.is_loopback()
        && !ip.is_private()
        && !ip.is_link_local()
        && !ip.is_multicast()
        && !ip.is_broadcast()
        && !in_net([0, 0, 0, 0], 8)
        && !in_net([100, 64, 0, 0], 10)
        && !in_net([192, 0, 0, 0], 24)
        && !in_net([192, 0, 2, 0], 24)
        && !in_net([192, 88, 99, 0], 24)
        && !in_net([198, 18, 0, 0], 15)
        && !in_net([198, 51, 100, 0], 24)
        && !in_net([203, 0, 113, 0], 24)
        && o[0] < 240;
    check(globally_routable)?;
    Ok(ip)
}

fn endpoint(value: &str, port: u16) -> io::Result<String> {
    Ok(format!("tcp://{}:{port}", public_ipv4(value)?))
}

fn endpoints(role: Role, config: &Config) -> io::Result<Endpoints> {
    check(config.role == role.name())?;
    let primary = endpoint(&config.primary, 11010)?;
    let standby = endpoint(&config.relay, 21776)?;
    check(config.primary != config.relay)?;
    let original = if role == Role::B {
        BTreeSet::new()
    } else {
        BTreeSet::from([primary])
    };
    Ok(Endpoints { original, standby })
}

fn current_home() -> io::Result<PathBuf> {
    env::var_os("HOME").map(PathBuf::from).ok_or_else(bad)
}

fn expected_home(role: Role) -> io::Result<PathBuf> {
    if role.is_mac() {
        Ok(current_home()?.join(MAC_BASE).join("standby"))
    } else {
        Ok(PathBuf::from(LINUX_HOME))
    }
}

fn executable_dir() -> io::Result<PathBuf> {
    let path = env::current_exe()?;
    Ok(fs::canonicalize(path)?
        .parent()
        .ok_or_else(bad)?
        .to_path_buf())
}

fn verify_installation(role: Role, dir: &Path) -> io::Result<()> {
    check(fs::canonicalize(dir)? == expected_home(role)?)?;
    let md = fs::metadata(dir)?;
    check(md.is_dir() && md.uid() == rustix::process::getuid().as_raw())?;
    check(md.permissions().mode() & 0o077 == 0)?;
    #[cfg(target_os = "macos")]
    check(role.is_mac() && rustix::process::geteuid().as_raw() != 0)?;
    #[cfg(target_os = "linux")]
    check(!role.is_mac() && rustix::process::geteuid().as_raw() == 0)?;
    Ok(())
}

fn config_path(dir: &Path) -> PathBuf {
    dir.join("endpoints.json")
}

fn read_config(role: Role, dir: &Path) -> io::Result<Endpoints> {
    let path = config_path(dir);
    let link = fs::symlink_metadata(&path)?;
    check(link.file_type().is_file() && !link.file_type().is_symlink())?;
    check(link.uid() == rustix::process::getuid().as_raw())?;
    check(link.permissions().mode() & 0o077 == 0)?;
    let mut raw = Vec::new();
    fs::File::open(path)?.take(4097).read_to_end(&mut raw)?;
    check(!raw.is_empty() && raw.len() <= 4096)?;
    let config: Config = serde_json::from_slice(&raw).map_err(|_| bad())?;
    endpoints(role, &config)
}

fn cli_path(role: Role, dir: &Path) -> io::Result<PathBuf> {
    if role.is_mac() {
        Ok(current_home()?.join(MAC_BASE).join("easytier-cli"))
    } else if role == Role::C {
        Ok(dir.join("easytier-cli"))
    } else {
        Ok(PathBuf::from("/opt/clusterpilot/bin/easytier-cli"))
    }
}

async fn cli(role: Role, dir: &Path, args: &[&str], read: bool) -> io::Result<Option<Value>> {
    let command = Command::new(cli_path(role, dir)?)
        .arg("-p")
        .arg(format!("127.0.0.1:{}", role.port()))
        .arg("-o")
        .arg("json")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = time::timeout(Duration::from_secs(5), command)
        .await
        .map_err(|_| bad())??;
    check(output.status.success())?;
    if read {
        Ok(Some(
            serde_json::from_slice(&output.stdout).map_err(|_| bad())?,
        ))
    } else {
        Ok(None)
    }
}

async fn connections(role: Role, dir: &Path) -> io::Result<BTreeMap<String, i64>> {
    let data = cli(role, dir, &["connector", "list"], true)
        .await?
        .ok_or_else(bad)?;
    let rows = data.as_array().ok_or_else(bad)?;
    let mut result = BTreeMap::new();
    for row in rows {
        let url = row
            .get("url")
            .and_then(|v| v.get("url"))
            .and_then(Value::as_str)
            .ok_or_else(bad)?
            .to_owned();
        let status = row.get("status").and_then(Value::as_i64).ok_or_else(bad)?;
        check(result.insert(url, status).is_none())?;
    }
    Ok(result)
}

fn native(role: Role, rows: &BTreeMap<String, i64>) -> BTreeSet<String> {
    if role.is_mac() {
        rows.keys()
            .filter(|key| {
                !PHYSICAL
                    .iter()
                    .any(|(_, endpoint)| *endpoint == key.as_str())
            })
            .cloned()
            .collect()
    } else {
        rows.keys().cloned().collect()
    }
}

async fn report(role: Role, dir: &Path, expected: &Endpoints) -> io::Result<Value> {
    let rows = connections(role, dir).await?;
    let configured = expected.original.clone();
    let with_standby: BTreeSet<String> = configured
        .iter()
        .cloned()
        .chain(std::iter::once(expected.standby.clone()))
        .collect();
    check([configured.clone(), with_standby].contains(&native(role, &rows)))?;
    let peers = cli(role, dir, &["peer"], true).await?.ok_or_else(bad)?;
    let peers = peers.as_array().ok_or_else(bad)?;
    let costs: Vec<Option<&str>> = peers
        .iter()
        .filter(|p| p.get("hostname").and_then(Value::as_str) == Some(RELAY))
        .map(|p| p.get("cost").and_then(Value::as_str))
        .collect();
    let original_up = expected
        .original
        .iter()
        .filter(|endpoint| rows.get(*endpoint) == Some(&0))
        .count();
    let transport_up = rows.get(&expected.standby) == Some(&0);
    let relay_seen = costs.as_slice() == [Some("p2p")];
    let mut state = json!({
        "original": expected.original.len(),
        "original_up": original_up,
        "configured": rows.contains_key(&expected.standby),
        "transport_up": transport_up,
        "relay_seen": relay_seen,
        "other_peers": peers.len().saturating_sub(costs.len() + 1),
    });
    if role.is_mac() {
        let physical_b = rows.get(PHYSICAL[0].1) == Some(&0);
        let physical_d = rows.get(PHYSICAL[1].1) == Some(&0);
        state["physical_B"] = json!(physical_b);
        state["physical_D"] = json!(physical_d);
        state["contact_B"] = json!(original_up > 0 || physical_b);
        state["contact_D"] = json!(transport_up || physical_d);
    }
    Ok(state)
}

/// Only retire the previous service once both paths have actually come up.
/// A connector may still be configured while its relay is unreachable.
fn require_ready(state: &Value, expected: &Endpoints) -> io::Result<()> {
    check(state["configured"] == true && state["transport_up"] == true)?;
    check(state["relay_seen"] == true)?;
    check(state["original_up"].as_u64() == Some(expected.original.len() as u64))
}

async fn converge(role: Role, dir: &Path, expected: &Endpoints, remove: bool) -> io::Result<()> {
    let rows = connections(role, dir).await?;
    let original = native(role, &rows);
    let mut with_standby = expected.original.clone();
    with_standby.insert(expected.standby.clone());
    check(original == expected.original || original == with_standby)?;
    let is_configured = rows.contains_key(&expected.standby);
    if is_configured == remove {
        cli(
            role,
            dir,
            &[
                "connector",
                if remove { "remove" } else { "add" },
                &expected.standby,
            ],
            false,
        )
        .await?;
    }
    let wanted = if remove {
        &expected.original
    } else {
        &with_standby
    };
    for _ in 0..12 {
        if native(role, &connections(role, dir).await?) == *wanted {
            return Ok(());
        }
        time::sleep(Duration::from_millis(300)).await;
    }
    Err(bad())
}

fn service(role: Role) -> io::Result<Vec<u8>> {
    check(!role.is_mac())?;
    let mesh = if role == Role::C {
        "clusterpilot-member-mesh.service"
    } else {
        "clusterpilot-easytier.service"
    };
    Ok(format!(
        "[Unit]\nDescription=ClusterPilot independent relay connector\nAfter={mesh}\nPartOf={mesh}\n\n[Service]\nType=oneshot\nExecStart={LINUX_HOME}/clusterpilot-standby {} ensure\nRemainAfterExit=yes\nTimeoutStartSec=60\nProtectSystem=strict\nProtectHome=yes\nNoNewPrivileges=yes\nPrivateTmp=yes\nPrivateDevices=yes\nRestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX\nIPAddressDeny=any\nIPAddressAllow=127.0.0.1\n\n[Install]\nWantedBy={mesh}\n",
        role.name()
    ).into_bytes())
}

fn legacy_service(role: Role) -> io::Result<Vec<u8>> {
    check(!role.is_mac())?;
    let mesh = if role == Role::C {
        "clusterpilot-member-mesh.service"
    } else {
        "clusterpilot-easytier.service"
    };
    Ok(format!(
        "[Unit]\nDescription=ClusterPilot independent relay connector\nAfter={mesh}\nPartOf={mesh}\n\n[Service]\nType=oneshot\nExecStart=/usr/bin/python3 -B {LINUX_HOME}/standby_peer.py {} ensure\nRemainAfterExit=yes\nTimeoutStartSec=60\nProtectSystem=strict\nProtectHome=yes\nNoNewPrivileges=yes\nPrivateTmp=yes\nPrivateDevices=yes\nRestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX\nIPAddressDeny=any\nIPAddressAllow=127.0.0.1\n\n[Install]\nWantedBy={mesh}\n",
        role.name()
    )
    .into_bytes())
}

fn migration_backup(dir: &Path) -> PathBuf {
    dir.join("migration.previous")
}

fn migration_marker(dir: &Path) -> PathBuf {
    dir.join("migration.role")
}

fn migration_active(dir: &Path) -> bool {
    migration_marker(dir).exists() || migration_backup(dir).exists()
}

fn replace_file(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let parent = path.parent().ok_or_else(bad)?;
    let temp = NamedTempFile::new_in(parent)?;
    temp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode))?;
    let mut file = temp.reopen()?;
    file.write_all(bytes)?;
    file.sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    fs::File::open(parent)?.sync_all()
}

fn write_migration_backup(role: Role, dir: &Path, previous: &[u8]) -> io::Result<()> {
    check(!migration_active(dir))?;
    let expected = if role.is_mac() {
        legacy_launch_agent()?
    } else {
        legacy_service(role)?
    };
    check(previous == expected.as_slice())?;
    write_exclusive(&migration_backup(dir), previous, 0o600)?;
    if let Err(error) = write_exclusive(&migration_marker(dir), role.name().as_bytes(), 0o600) {
        fs::remove_file(migration_backup(dir))?;
        return Err(error);
    }
    Ok(())
}

fn read_migration_backup(role: Role, dir: &Path) -> io::Result<Vec<u8>> {
    let marker = secure_owned_data(&migration_marker(dir), 0o600)?;
    check(marker == role.name().as_bytes())?;
    let previous = secure_owned_data(&migration_backup(dir), 0o600)?;
    let expected = if role.is_mac() {
        legacy_launch_agent()?
    } else {
        legacy_service(role)?
    };
    check(previous == expected)?;
    Ok(previous)
}

fn secure_owned_data(path: &Path, mode: u32) -> io::Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)?;
    check(metadata.file_type().is_file() && !metadata.file_type().is_symlink())?;
    check(metadata.uid() == rustix::process::getuid().as_raw())?;
    check(metadata.mode() & 0o777 == mode && metadata.nlink() == 1)?;
    check(fs::canonicalize(path)? == path)?;
    fs::read(path)
}

fn current_file_bytes(path: &Path, mode: u32) -> io::Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)?;
    check(metadata.file_type().is_file() && !metadata.file_type().is_symlink())?;
    check(metadata.uid() == rustix::process::getuid().as_raw())?;
    check(metadata.mode() & 0o777 == mode && metadata.nlink() == 1)?;
    check(fs::canonicalize(path)? == path)?;
    fs::read(path)
}

fn verify_current_file(path: &Path, mode: u32, expected: &[u8]) -> io::Result<()> {
    check(current_file_bytes(path, mode)? == expected)
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn launch_agent() -> io::Result<Vec<u8>> {
    let binary = current_home()?
        .join(MAC_BASE)
        .join("standby/clusterpilot-standby");
    let binary = xml_escape(&binary.to_string_lossy());
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>{LABEL}</string><key>ProgramArguments</key><array><string>{binary}</string><string>Mac</string><string>ensure</string></array><key>RunAtLoad</key><true/><key>StartInterval</key><integer>120</integer><key>ProcessType</key><string>Background</string><key>StandardOutPath</key><string>/dev/null</string><key>StandardErrorPath</key><string>/dev/null</string></dict></plist>\n"
    ).into_bytes())
}

fn legacy_launch_agent() -> io::Result<Vec<u8>> {
    let script = xml_escape(&executable_dir()?.join("standby_peer.py").to_string_lossy());
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>Label</key>\n\t<string>{LABEL}</string>\n\t<key>ProcessType</key>\n\t<string>Background</string>\n\t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>/usr/bin/python3</string>\n\t\t<string>-B</string>\n\t\t<string>{script}</string>\n\t\t<string>Mac</string>\n\t\t<string>ensure</string>\n\t</array>\n\t<key>RunAtLoad</key>\n\t<true/>\n\t<key>StandardErrorPath</key>\n\t<string>/dev/null</string>\n\t<key>StandardOutPath</key>\n\t<string>/dev/null</string>\n\t<key>StartInterval</key>\n\t<integer>120</integer>\n</dict>\n</plist>\n"
    )
    .into_bytes())
}

fn restore_agent() -> io::Result<Vec<u8>> {
    let binary = xml_escape(
        &current_home()?
            .join(MAC_BASE)
            .join("standby/clusterpilot-standby")
            .to_string_lossy(),
    );
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>{RESTORE_LABEL}</string><key>ProgramArguments</key><array><string>{binary}</string><string>Mac</string><string>rollback-migration</string></array><key>RunAtLoad</key><false/><key>StartInterval</key><integer>720</integer><key>ProcessType</key><string>Background</string><key>StandardOutPath</key><string>/dev/null</string><key>StandardErrorPath</key><string>/dev/null</string></dict></plist>\n"
    )
    .into_bytes())
}

async fn system(args: &[&str]) -> io::Result<std::process::Output> {
    let output = time::timeout(
        Duration::from_secs(65),
        Command::new(args[0])
            .args(&args[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| bad())??;
    check(output.status.success())?;
    Ok(output)
}

async fn arm_rollback_timer(role: Role) -> io::Result<()> {
    let executable = env::current_exe()?;
    let timer = format!("{RESTORE_TIMER}-{}", role.name().to_lowercase());
    system(&[
        "systemd-run",
        "--quiet",
        "--collect",
        "--on-active=12m",
        "--timer-property=AccuracySec=1s",
        &format!("--unit={timer}"),
        executable.to_str().ok_or_else(bad)?,
        role.name(),
        "rollback-migration",
    ])
    .await?;
    system(&["systemctl", "is-active", &format!("{timer}.timer")]).await?;
    Ok(())
}

async fn stop_rollback_timer(role: Role) -> io::Result<()> {
    if role.is_mac() {
        return stop_restore_agent().await;
    }
    let timer = format!("{}-{}.timer", RESTORE_TIMER, role.name().to_lowercase());
    let status = Command::new("systemctl")
        .arg("is-active")
        .arg("--quiet")
        .arg(&timer)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await?;
    if status.status.success() {
        system(&["systemctl", "stop", &timer]).await?;
    }
    Ok(())
}

fn restore_agent_path() -> io::Result<PathBuf> {
    Ok(current_home()?
        .join("Library/LaunchAgents")
        .join(format!("{RESTORE_LABEL}.plist")))
}

async fn agent_loaded(label: &str) -> io::Result<bool> {
    let domain = format!("gui/{}", rustix::process::getuid().as_raw());
    let output = Command::new("launchctl")
        .arg("print")
        .arg(format!("{domain}/{label}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await?;
    Ok(output.status.success())
}

async fn bootout_agent(label: &str) -> io::Result<()> {
    let domain = format!("gui/{}", rustix::process::getuid().as_raw());
    if agent_loaded(label).await? {
        system(&["launchctl", "bootout", &format!("{domain}/{label}")]).await?;
    }
    Ok(())
}

async fn stop_restore_agent() -> io::Result<()> {
    let path = restore_agent_path()?;
    if path.exists() {
        check(fs::read(&path)? == restore_agent()?)?;
        fs::remove_file(path)?;
        bootout_agent(RESTORE_LABEL).await?;
    } else if agent_loaded(RESTORE_LABEL).await? {
        bootout_agent(RESTORE_LABEL).await?;
    }
    Ok(())
}

async fn arm_restore_agent() -> io::Result<()> {
    let path = restore_agent_path()?;
    write_exclusive(&path, &restore_agent()?, 0o600)?;
    let domain = format!("gui/{}", rustix::process::getuid().as_raw());
    system(&[
        "launchctl",
        "bootstrap",
        &domain,
        path.to_str().ok_or_else(bad)?,
    ])
    .await?;
    check(agent_loaded(RESTORE_LABEL).await?)
}

async fn migrate_mac(role: Role, dir: &Path, expected: &Endpoints) -> io::Result<()> {
    check(role.is_mac())?;
    let installed = current_home()?
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist"));
    let previous = legacy_launch_agent()?;
    verify_current_file(&installed, 0o600, &previous)?;
    check(agent_loaded(LABEL).await?)?;
    let rows = connections(role, dir).await?;
    let configured = native(role, &rows);
    let mut with_standby = expected.original.clone();
    with_standby.insert(expected.standby.clone());
    check(configured == expected.original || configured == with_standby)?;
    check(!restore_agent_path()?.exists())?;
    write_migration_backup(role, dir, &previous)?;
    if let Err(error) = arm_restore_agent().await {
        let _ = stop_restore_agent().await;
        fs::remove_file(migration_marker(dir))?;
        fs::remove_file(migration_backup(dir))?;
        return Err(error);
    }
    let result = async {
        bootout_agent(LABEL).await?;
        replace_file(&installed, &launch_agent()?, 0o600)?;
        let domain = format!("gui/{}", rustix::process::getuid().as_raw());
        system(&[
            "launchctl",
            "bootstrap",
            &domain,
            installed.to_str().ok_or_else(bad)?,
        ])
        .await?;
        check(agent_loaded(LABEL).await?)?;
        converge(role, dir, expected, false).await?;
        Ok::<(), io::Error>(())
    }
    .await;
    if let Err(error) = result {
        rollback_migration(role, dir).await?;
        return Err(error);
    }
    println!("standby LaunchAgent migrated; confirm within 12 minutes");
    Ok(())
}

async fn rollback_mac_migration(dir: &Path) -> io::Result<()> {
    let previous = read_migration_backup(Role::Mac, dir)?;
    let installed = current_home()?
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist"));
    let active = current_file_bytes(&installed, 0o600)?;
    check(active == launch_agent()? || active == previous)?;
    bootout_agent(LABEL).await?;
    if active != previous {
        replace_file(&installed, &previous, 0o600)?;
    }
    let domain = format!("gui/{}", rustix::process::getuid().as_raw());
    system(&[
        "launchctl",
        "bootstrap",
        &domain,
        installed.to_str().ok_or_else(bad)?,
    ])
    .await?;
    check(agent_loaded(LABEL).await?)?;
    stop_restore_agent().await?;
    fs::remove_file(migration_marker(dir))?;
    fs::remove_file(migration_backup(dir))?;
    fs::File::open(dir)?.sync_all()?;
    println!("standby LaunchAgent restored to its prior implementation");
    Ok(())
}

async fn confirm_mac_migration(dir: &Path, expected: &Endpoints) -> io::Result<bool> {
    if !migration_active(dir) {
        return Ok(false);
    }
    let _ = read_migration_backup(Role::Mac, dir)?;
    let installed = current_home()?
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist"));
    verify_current_file(&installed, 0o600, &launch_agent()?)?;
    check(agent_loaded(LABEL).await?)?;
    require_ready(&report(Role::Mac, dir, expected).await?, expected)?;
    stop_restore_agent().await?;
    fs::remove_file(migration_marker(dir))?;
    fs::remove_file(migration_backup(dir))?;
    fs::File::open(dir)?.sync_all()?;
    println!("standby Rust LaunchAgent confirmed");
    Ok(true)
}

async fn rollback_migration(role: Role, dir: &Path) -> io::Result<()> {
    if role.is_mac() {
        return rollback_mac_migration(dir).await;
    }
    let previous = read_migration_backup(role, dir)?;
    let installed = Path::new(LINUX_UNIT);
    let active = current_file_bytes(installed, 0o644)?;
    check(active == service(role)? || active == previous)?;
    if active != previous {
        replace_file(installed, &previous, 0o644)?;
    }
    system(&["systemctl", "daemon-reload"]).await?;
    system(&["systemctl", "restart", UNIT]).await?;
    system(&["systemctl", "is-active", UNIT]).await?;
    stop_rollback_timer(role).await?;
    fs::remove_file(migration_marker(dir))?;
    fs::remove_file(migration_backup(dir))?;
    fs::File::open(dir)?.sync_all()?;
    println!("standby service restored to its prior implementation");
    Ok(())
}

async fn migrate_linux(role: Role, dir: &Path, expected: &Endpoints) -> io::Result<()> {
    check(!role.is_mac())?;
    let installed = Path::new(LINUX_UNIT);
    let previous = legacy_service(role)?;
    verify_current_file(installed, 0o644, &previous)?;
    system(&["systemctl", "is-active", UNIT]).await?;
    let rows = connections(role, dir).await?;
    let configured = native(role, &rows);
    let mut with_standby = expected.original.clone();
    with_standby.insert(expected.standby.clone());
    check(configured == expected.original || configured == with_standby)?;
    write_migration_backup(role, dir, &previous)?;
    if let Err(error) = arm_rollback_timer(role).await {
        fs::remove_file(migration_marker(dir))?;
        fs::remove_file(migration_backup(dir))?;
        return Err(error);
    }
    let result = async {
        replace_file(installed, &service(role)?, 0o644)?;
        system(&["systemctl", "daemon-reload"]).await?;
        system(&["systemctl", "restart", UNIT]).await?;
        system(&["systemctl", "is-active", UNIT]).await?;
        converge(role, dir, expected, false).await?;
        Ok::<(), io::Error>(())
    }
    .await;
    if let Err(error) = result {
        rollback_migration(role, dir).await?;
        return Err(error);
    }
    println!("standby service migrated; confirm within 12 minutes");
    Ok(())
}

async fn confirm_migration(role: Role, dir: &Path, expected: &Endpoints) -> io::Result<bool> {
    if !migration_active(dir) {
        return Ok(false);
    }
    if role.is_mac() {
        return confirm_mac_migration(dir, expected).await;
    }
    let _ = read_migration_backup(role, dir)?;
    verify_current_file(Path::new(LINUX_UNIT), 0o644, &service(role)?)?;
    system(&["systemctl", "is-active", UNIT]).await?;
    require_ready(&report(role, dir, expected).await?, expected)?;
    stop_rollback_timer(role).await?;
    fs::remove_file(migration_marker(dir))?;
    fs::remove_file(migration_backup(dir))?;
    fs::File::open(dir)?.sync_all()?;
    println!("standby Rust service confirmed");
    Ok(true)
}

fn write_exclusive(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::File::open(path.parent().ok_or_else(bad)?)?.sync_all()
}

async fn persist(role: Role, remove: bool) -> io::Result<()> {
    let path = if role.is_mac() {
        current_home()?
            .join("Library/LaunchAgents")
            .join(format!("{LABEL}.plist"))
    } else {
        PathBuf::from("/etc/systemd/system").join(UNIT)
    };
    let data = if role.is_mac() {
        launch_agent()?
    } else {
        service(role)?
    };
    if remove {
        if path.exists() {
            let md = fs::symlink_metadata(&path)?;
            check(md.file_type().is_file() && !md.file_type().is_symlink())?;
            check(fs::read(&path)? == data)?;
            if role.is_mac() {
                let target = format!("gui/{}", rustix::process::getuid().as_raw());
                let p = Command::new("launchctl")
                    .arg("print")
                    .arg(format!("{target}/{LABEL}"))
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .output()
                    .await?;
                if p.status.success() {
                    system(&["launchctl", "bootout", &format!("{target}/{LABEL}")]).await?;
                }
            } else {
                system(&["systemctl", "disable", "--now", UNIT]).await?;
            }
            fs::remove_file(path)?;
            if !role.is_mac() {
                system(&["systemctl", "daemon-reload"]).await?;
            }
        }
        return Ok(());
    }
    write_exclusive(&path, &data, if role.is_mac() { 0o600 } else { 0o644 })?;
    if role.is_mac() {
        let target = format!("gui/{}", rustix::process::getuid().as_raw());
        system(&["launchctl", "bootstrap", &target, &path.to_string_lossy()]).await?;
    } else {
        system(&["systemctl", "daemon-reload"]).await?;
        system(&["systemctl", "enable", "--now", UNIT]).await?;
    }
    Ok(())
}

async fn run(args: &[String]) -> io::Result<()> {
    check(args.len() == 2)?;
    let role = Role::parse(&args[0])?;
    check(matches!(
        args[1].as_str(),
        "prepare"
            | "attach"
            | "ensure"
            | "verify"
            | "confirm"
            | "rollback"
            | "migrate"
            | "rollback-migration"
    ))?;
    let dir = executable_dir()?;
    verify_installation(role, &dir)?;
    let action = args[1].as_str();
    if action == "prepare" {
        let mut raw = Vec::new();
        io::stdin().take(4097).read_to_end(&mut raw)?;
        check(!raw.is_empty() && raw.len() <= 4096)?;
        let config: Config = serde_json::from_slice(&raw).map_err(|_| bad())?;
        let expected = endpoints(role, &config)?;
        check(
            connections(role, &dir)
                .await?
                .keys()
                .cloned()
                .collect::<BTreeSet<_>>()
                == expected.original,
        )?;
        let startup = if role.is_mac() {
            current_home()?
                .join("Library/LaunchAgents")
                .join(format!("{LABEL}.plist"))
        } else {
            PathBuf::from("/etc/systemd/system").join(UNIT)
        };
        check(!startup.exists())?;
        let mut bytes = serde_json::to_vec(&config).map_err(|_| bad())?;
        bytes.push(b'\n');
        write_exclusive(&config_path(&dir), &bytes, 0o600)?;
        println!("connector prepared {}", role.name());
        return Ok(());
    }
    if action == "rollback-migration" && !migration_active(&dir) {
        return Ok(());
    }
    if action == "rollback" && migration_active(&dir) {
        return rollback_migration(role, &dir).await;
    }
    if action == "rollback-migration" {
        return rollback_migration(role, &dir).await;
    }
    let expected = read_config(role, &dir)?;
    if action == "migrate" {
        return if role.is_mac() {
            migrate_mac(role, &dir, &expected).await
        } else {
            migrate_linux(role, &dir, &expected).await
        };
    }
    if action == "confirm" && confirm_migration(role, &dir, &expected).await? {
        return Ok(());
    }
    if action == "ensure" {
        for attempt in 0..12 {
            match converge(role, &dir, &expected, false).await {
                Ok(()) => return Ok(()),
                Err(_) if attempt < 11 => time::sleep(Duration::from_secs(1)).await,
                Err(error) => return Err(error),
            }
        }
        return Err(bad());
    }
    if action == "attach" {
        converge(role, &dir, &expected, false).await?;
    }
    if action == "rollback" {
        persist(role, true).await?;
        converge(role, &dir, &expected, true).await?;
    }
    let state = report(role, &dir, &expected).await?;
    println!("{} {}", role.name(), state);
    if action == "confirm" {
        require_ready(&state, &expected)?;
        persist(role, false).await?;
    }
    Ok(())
}

pub async fn entry() {
    let args: Vec<String> = env::args().skip(1).collect();
    if run(&args).await.is_err() {
        eprintln!("standby command failed: verify local installation and connector state");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_requires_live_original_and_verified_standby() {
        let expected = Endpoints {
            original: BTreeSet::from(["tcp://primary".to_string()]),
            standby: "tcp://relay".to_string(),
        };
        let ok = json!({"configured":true,"relay_seen":true,"transport_up":true,"original_up":1});
        require_ready(&ok, &expected).unwrap();
        for field in ["configured", "relay_seen", "transport_up", "original_up"] {
            let mut state = ok.clone();
            state[field] = if field == "original_up" {
                json!(0)
            } else {
                json!(false)
            };
            assert!(require_ready(&state, &expected).is_err());
            state.as_object_mut().unwrap().remove(field);
            assert!(require_ready(&state, &expected).is_err());
        }
    }

    #[test]
    fn accepts_only_public_ipv4_and_exact_roles() {
        assert_eq!(public_ipv4("9.9.9.9").unwrap().to_string(), "9.9.9.9");
        for ip in [
            "0.1.2.3",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.1.1",
            "172.16.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
        ] {
            assert!(public_ipv4(ip).is_err(), "accepted {ip}");
        }
        assert!(Role::parse("Mac").is_ok());
        assert!(Role::parse("D").is_err());
    }

    #[test]
    fn preserves_original_endpoint_and_rejects_cross_role_config() {
        let config = Config {
            role: "A".into(),
            primary: "9.9.9.9".into(),
            relay: "208.67.222.222".into(),
        };
        let value = endpoints(Role::A, &config).unwrap();
        assert_eq!(
            value.original,
            BTreeSet::from(["tcp://9.9.9.9:11010".into()])
        );
        assert_eq!(value.standby, "tcp://208.67.222.222:21776");
        let config = Config {
            role: "B".into(),
            primary: "9.9.9.9".into(),
            relay: "208.67.222.222".into(),
        };
        assert!(endpoints(Role::A, &config).is_err());
    }

    #[test]
    fn systemd_entry_executes_rust_and_keeps_mesh_ordering() {
        let a = String::from_utf8(service(Role::A).unwrap()).unwrap();
        let c = String::from_utf8(service(Role::C).unwrap()).unwrap();
        assert!(a.contains("ExecStart=/opt/clusterpilot-standby/clusterpilot-standby A ensure"));
        assert!(a.contains("After=clusterpilot-easytier.service"));
        assert!(c.contains("After=clusterpilot-member-mesh.service"));
        assert!(!a.contains("python"));
    }

    #[test]
    fn launch_agent_escapes_user_home_and_uses_rust_binary() {
        let xml = String::from_utf8(launch_agent().unwrap()).unwrap();
        assert!(xml.contains("clusterpilot-standby</string>"));
        assert!(!xml.contains("python3"));
        assert_eq!(xml_escape("x<&\""), "x&lt;&amp;&quot;");
    }

    #[test]
    fn migration_and_restore_plists_use_the_expected_launchd_contract() {
        let legacy = String::from_utf8(legacy_launch_agent().unwrap()).unwrap();
        assert!(legacy.contains("<key>Label</key>\n\t<string>org.clusterpilot.standby</string>"));
        assert!(legacy.contains("<string>/usr/bin/python3</string>"));
        assert!(legacy.contains("standby_peer.py</string>"));
        assert!(legacy.contains("<integer>120</integer>"));

        let watchdog = String::from_utf8(restore_agent().unwrap()).unwrap();
        assert!(watchdog.contains("<string>org.clusterpilot.standby.restore</string>"));
        assert!(watchdog.contains("<string>Mac</string><string>rollback-migration</string>"));
        assert!(watchdog.contains("<false/><key>StartInterval</key><integer>720</integer>"));
        assert!(!watchdog.contains("python3"));
    }

    #[test]
    fn migration_only_accepts_the_exact_legacy_service_and_keeps_a_private_backup() {
        let linux = String::from_utf8(legacy_service(Role::A).unwrap()).unwrap();
        assert!(linux.contains(
            "ExecStart=/usr/bin/python3 -B /opt/clusterpilot-standby/standby_peer.py A ensure"
        ));
        assert!(linux.contains("After=clusterpilot-easytier.service"));
        let member = String::from_utf8(legacy_service(Role::C).unwrap()).unwrap();
        assert!(member.contains("After=clusterpilot-member-mesh.service"));
        assert!(legacy_service(Role::Mac).is_err());

        let dir = tempfile::tempdir().unwrap();
        let dir_path = fs::canonicalize(dir.path()).unwrap();
        let previous = legacy_service(Role::A).unwrap();
        write_migration_backup(Role::A, &dir_path, &previous).unwrap();
        assert_eq!(read_migration_backup(Role::A, &dir_path).unwrap(), previous);
        assert!(write_migration_backup(Role::A, &dir_path, b"unexpected unit").is_err());
        assert!(read_migration_backup(Role::B, &dir_path).is_err());
    }

    #[test]
    fn atomic_service_replacement_preserves_mode_and_rejects_symlinks_at_caller() {
        let dir = tempfile::tempdir().unwrap();
        let unit = dir.path().join("clusterpilot-standby.service");
        fs::write(&unit, b"old").unwrap();
        replace_file(&unit, b"new", 0o644).unwrap();
        assert_eq!(fs::read(&unit).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&unit).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }

    #[test]
    fn mac_native_filter_only_excludes_the_two_managed_connectors() {
        let rows = BTreeMap::from([
            (PHYSICAL[0].1.to_owned(), 0),
            (PHYSICAL[1].1.to_owned(), 0),
            ("tcp://9.9.9.9:11010".into(), 0),
        ]);
        assert_eq!(
            native(Role::Mac, &rows),
            BTreeSet::from(["tcp://9.9.9.9:11010".into()])
        );
        assert_eq!(native(Role::A, &rows).len(), 3);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn connector_reconciliation_adds_and_removes_only_the_standby_path() {
        let dir = tempfile::tempdir().unwrap();
        let primary = "tcp://9.9.9.9:11010";
        let relay = "tcp://208.67.222.222:21776";
        let state = dir.path().join("connectors.json");
        fs::write(
            &state,
            format!("[{{\"url\":{{\"url\":\"{primary}\"}},\"status\":0}}]"),
        )
        .unwrap();
        let script = dir.path().join("easytier-cli");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nD=$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)\nS=\"$D/connectors.json\"\ncase \"$5:$6\" in\n  connector:list) cat \"$S\" ;;\n  connector:add) printf '%s' '[{{\"url\":{{\"url\":\"{primary}\"}},\"status\":0}},{{\"url\":{{\"url\":\"{relay}\"}},\"status\":0}}]' > \"$S\" ;;\n  connector:remove) printf '%s' '[{{\"url\":{{\"url\":\"{primary}\"}},\"status\":0}}]' > \"$S\" ;;\n  peer:) printf '%s' '[{{\"hostname\":\"{RELAY}\",\"cost\":\"p2p\"}}]' ;;\n  *) exit 2 ;;\nesac\n"
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let expected = Endpoints {
            original: BTreeSet::from([primary.into()]),
            standby: relay.into(),
        };

        converge(Role::C, dir.path(), &expected, false)
            .await
            .unwrap();
        let state_after_add = report(Role::C, dir.path(), &expected).await.unwrap();
        assert_eq!(state_after_add["configured"], true);
        assert_eq!(state_after_add["transport_up"], true);
        assert_eq!(state_after_add["original_up"], 1);

        converge(Role::C, dir.path(), &expected, true)
            .await
            .unwrap();
        let state_after_remove = report(Role::C, dir.path(), &expected).await.unwrap();
        assert_eq!(state_after_remove["configured"], false);
        assert_eq!(state_after_remove["original_up"], 1);
    }
}
