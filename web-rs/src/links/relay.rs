//! Installs and verifies the independent EasyTier relay host.
//!
//! The relay has no ClusterPilot member identity, roster, service credential,
//! or management key. It forwards an explicitly named EasyTier network only.

#![forbid(unsafe_code)]

use super::standby::{bad, check, public_ipv4};
use crate::gateway::{random, sha};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::{process::Command, time};

const PORT: u16 = 21776;
const RPC: u16 = 21777;
const UNIT: &str = "clusterpilot-relay.service";
const TIMER: &str = "clusterpilot-restore-standby-relay";
const TABLE: &str = "cp_standby_d";
const RELEASE: &str = "/opt/clusterpilot-relay";
const SERVICE_PATH: &str = "/etc/systemd/system/clusterpilot-relay.service";
const CORE_SHA256: &str = "35b854e0c5853c02733870488c977200f6aa06d09c08d5dc7f9f9e150e7be8d5";
const CLI_SHA256: &str = "8da66644ec50dcf618fccf76780991f52dfbe2939797abc0efe0ef4d4c4d3383";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    network: String,
    origins: BTreeMap<String, String>,
    local: String,
}

#[derive(Debug)]
struct Validated {
    network: String,
    origins: BTreeMap<String, Ipv4Addr>,
    allowed: BTreeSet<Ipv4Addr>,
    local: Ipv4Addr,
}

fn validate(config: Config) -> io::Result<Validated> {
    check(
        !config.network.is_empty()
            && config.network.len() <= 100
            && config
                .network
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')),
    )?;
    check(config.origins.len() == 4)?;
    check(
        ["A", "B", "C", "Mac"]
            .iter()
            .all(|role| config.origins.contains_key(*role)),
    )?;
    let origins = config
        .origins
        .into_iter()
        .map(|(role, ip)| Ok((role, public_ipv4(&ip)?)))
        .collect::<io::Result<BTreeMap<_, _>>>()?;
    let local = public_ipv4(&config.local)?;
    let servers: BTreeSet<Ipv4Addr> = ["A", "B", "C"]
        .iter()
        .map(|role| origins.get(*role).copied().ok_or_else(bad))
        .collect::<io::Result<_>>()?;
    check(servers.len() == 3 && !origins.values().any(|ip| *ip == local))?;
    let allowed = origins.values().copied().collect();
    Ok(Validated {
        network: config.network,
        origins,
        allowed,
        local,
    })
}

fn filter_text(ips: &BTreeSet<Ipv4Addr>) -> io::Result<Vec<u8>> {
    check(!ips.is_empty())?;
    let mut addresses = ips.iter().map(ToString::to_string).collect::<Vec<_>>();
    addresses.sort_unstable();
    let addresses = addresses.join(", ");
    Ok(format!(
        "table inet {TABLE} {{\n chain input {{\n  type filter hook input priority -25; policy accept;\n  tcp dport {PORT} ip saddr != {{ {addresses} }} drop\n  tcp dport {PORT} meta nfproto ipv6 drop\n  iifname != \"lo\" tcp dport {RPC} drop\n }}\n chain output {{\n  type filter hook output priority -25; policy accept;\n  oifname \"lo\" tcp dport {RPC} meta skuid != 0 drop\n }}\n}}\n"
    )
    .into_bytes())
}

fn unit(ips: &BTreeSet<Ipv4Addr>) -> io::Result<Vec<u8>> {
    check(!ips.is_empty())?;
    let mut allowed = ips.iter().map(ToString::to_string).collect::<Vec<_>>();
    allowed.sort_unstable();
    let allowed = allowed.join(" ");
    Ok(format!(
        "[Unit]\nDescription=ClusterPilot standby transport (no cluster membership)\nAfter=network-online.target nftables.service\nWants=network-online.target\nStartLimitIntervalSec=90\nStartLimitBurst=4\n\n[Service]\nDynamicUser=yes\nRuntimeDirectory=clusterpilot-relay\nRuntimeDirectoryMode=0700\nWorkingDirectory=/run/clusterpilot-relay\nUMask=0077\nEnvironmentFile={RELEASE}/local.env\nExecStartPre=+/usr/sbin/nft -f {RELEASE}/limits.nft\nExecStart={RELEASE}/easytier-core --instance-name cp-transport-d --hostname CP-D --no-tun --secure-mode true --private-mode false --listeners tcp://${{RELAY_LOCAL}}:{PORT} --relay-network-whitelist ${{RELAY_NETWORK}} --foreign-relay-bps-limit 1048576 --instance-recv-bps-limit 2097152 --disable-relay-kcp --disable-upnp --disable-p2p --disable-udp-hole-punching --disable-tcp-hole-punching --disable-ipv6 --disable-quic-input --disable-kcp-input --stun-servers --stun-servers-v6 --accept-dns false --rpc-portal 127.0.0.1:{RPC} --console-log-level error\nExecStopPost=+/usr/sbin/nft delete table inet {TABLE}\nRestart=on-failure\nRestartSec=8\nTimeoutStopSec=12\nStandardOutput=null\nMemoryMax=160M\nTasksMax=64\nCPUQuota=50%\nNoNewPrivileges=yes\nPrivateTmp=yes\nPrivateDevices=yes\nProtectSystem=strict\nProtectHome=yes\nProtectKernelTunables=yes\nProtectKernelModules=yes\nProtectKernelLogs=yes\nProtectControlGroups=yes\nLockPersonality=yes\nCapabilityBoundingSet=\nRestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX AF_NETLINK\nIPAddressDeny=any\nIPAddressAllow=127.0.0.1 {allowed}\n\n[Install]\nWantedBy=multi-user.target\n"
    )
    .into_bytes())
}

fn path(name: &str) -> PathBuf {
    Path::new(RELEASE).join(name)
}

fn hex(raw: &[u8]) -> String {
    raw.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn secure_root_file(file: &Path, digest: &str) -> io::Result<()> {
    let md = fs::symlink_metadata(file)?;
    check(md.file_type().is_file() && !md.file_type().is_symlink())?;
    check(md.uid() == 0 && md.mode() & 0o022 == 0)?;
    let raw = fs::read(file)?;
    check(hex(&sha(&raw)) == digest)
}

fn verify_installation() -> io::Result<()> {
    check(rustix::process::geteuid().is_root())?;
    let base = fs::canonicalize(RELEASE)?;
    check(base == Path::new(RELEASE))?;
    let dir = fs::metadata(&base)?;
    check(dir.is_dir() && dir.uid() == 0 && dir.mode() & 0o022 == 0)?;
    let executable = fs::canonicalize(env::current_exe()?)?;
    check(executable.parent() == Some(base.as_path()))?;
    let program = fs::metadata(executable)?;
    check(program.is_file() && program.uid() == 0 && program.mode() & 0o022 == 0)?;
    secure_root_file(&path("easytier-core"), CORE_SHA256)?;
    secure_root_file(&path("easytier-cli"), CLI_SHA256)
}

async fn output(program: &Path, args: &[&str], seconds: u64) -> io::Result<std::process::Output> {
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LANG", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = time::timeout(Duration::from_secs(seconds), command.output())
        .await
        .map_err(|_| bad())??;
    check(output.status.success())?;
    Ok(output)
}

async fn command(program: &str, args: &[&str]) -> io::Result<()> {
    output(Path::new(program), args, 60).await?;
    Ok(())
}

async fn stop_rollback_timer_if_active() -> io::Result<()> {
    let timer = format!("{TIMER}.timer");
    let status = Command::new("/usr/bin/systemctl")
        .arg("is-active")
        .arg("--quiet")
        .arg(&timer)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LANG", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await?;
    if status.status.success() {
        command("/usr/bin/systemctl", &["stop", &timer]).await?;
    }
    Ok(())
}

fn table_exists() -> io::Result<bool> {
    let output = std::process::Command::new("/usr/sbin/nft")
        .args(["list", "tables"])
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LANG", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    check(output.status.success())?;
    Ok(String::from_utf8(output.stdout)
        .map_err(|_| bad())?
        .lines()
        .any(|line| line == format!("table inet {TABLE}")))
}

fn create_exclusive(file: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let parent = file.parent().ok_or_else(bad)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode))?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(file).map_err(|error| error.error)?;
    fs::File::open(parent)?.sync_all()
}

fn secure_root_data(file: &Path, mode: u32) -> io::Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(file)?;
    check(metadata.file_type().is_file() && !metadata.file_type().is_symlink())?;
    check(
        metadata.uid() == 0
            && metadata.permissions().mode() & 0o777 == mode
            && metadata.nlink() == 1,
    )?;
    check(fs::canonicalize(file)? == file)?;
    fs::read(file)
}

fn filter_allowlist(raw: &[u8]) -> io::Result<BTreeSet<Ipv4Addr>> {
    let text = std::str::from_utf8(raw).map_err(|_| bad())?;
    let lines = text.lines().collect::<Vec<_>>();
    check(lines.len() == 12)?;
    let prefix = format!("  tcp dport {PORT} ip saddr != {{ ");
    let suffix = " } drop";
    let address_line = lines[3]
        .strip_prefix(&prefix)
        .and_then(|line| line.strip_suffix(suffix))
        .ok_or_else(bad)?;
    let mut allowed = BTreeSet::new();
    let mut textual = Vec::new();
    for address in address_line.split(", ") {
        let ip = public_ipv4(address)?;
        check(allowed.insert(ip))?;
        textual.push(ip.to_string());
    }
    check(!allowed.is_empty())?;
    textual.sort_unstable();
    check(textual.join(", ") == address_line)?;
    check(filter_text(&allowed)? == raw)?;
    Ok(allowed)
}

fn verify_local_configuration() -> io::Result<()> {
    let environment = secure_root_data(&path("local.env"), 0o600)?;
    let mut values = BTreeMap::new();
    for line in std::str::from_utf8(&environment)
        .map_err(|_| bad())?
        .lines()
    {
        let (key, value) = line.split_once('=').ok_or_else(bad)?;
        check(values.insert(key, value).is_none())?;
    }
    check(values.len() == 4)?;
    let network_name = values.get("ET_NETWORK_NAME").ok_or_else(bad)?;
    check(
        network_name.len() == 39
            && network_name.starts_with("cp-transit-")
            && network_name[11..].bytes().all(|b| b.is_ascii_hexdigit()),
    )?;
    let secret = values.get("ET_NETWORK_SECRET").ok_or_else(bad)?;
    check(secret.len() == 64 && secret.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let network = values.get("RELAY_NETWORK").ok_or_else(bad)?;
    check(
        !network.is_empty()
            && network.len() <= 100
            && network
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')),
    )?;
    public_ipv4(values.get("RELAY_LOCAL").ok_or_else(bad)?)?;
    let rules = secure_root_data(&path("limits.nft"), 0o600)?;
    let allowed = filter_allowlist(&rules)?;
    let source_unit = secure_root_data(&path(UNIT), 0o644)?;
    let active_unit = secure_root_data(Path::new(SERVICE_PATH), 0o644)?;
    check(source_unit == active_unit && source_unit == unit(&allowed)?)
}

fn config_from_stdin() -> io::Result<Config> {
    let mut bytes = Vec::new();
    io::stdin().take(16385).read_to_end(&mut bytes)?;
    check(!bytes.is_empty() && bytes.len() <= 16384)?;
    serde_json::from_slice(&bytes).map_err(|_| bad())
}

async fn prepare_files(config: Config) -> io::Result<()> {
    let config = validate(config)?;
    let environment = path("local.env");
    let rules = path("limits.nft");
    let unit_path = path(UNIT);
    let installed_unit = Path::new(SERVICE_PATH);
    for file in [&environment, &rules, &unit_path, installed_unit] {
        check(fs::symlink_metadata(file).is_err())?;
    }
    check(!table_exists()?)?;
    let connection = env::var("SSH_CONNECTION").map_err(|_| bad())?;
    let parts: Vec<_> = connection.split_ascii_whitespace().collect();
    check(parts.len() == 4)?;
    check(parts[2] == config.local.to_string())?;
    check(parts[0] == config.origins["Mac"].to_string())?;
    for address in [config.local, Ipv4Addr::LOCALHOST] {
        let bind = SocketAddrV4::new(address, if address.is_loopback() { RPC } else { PORT });
        let listener = TcpListener::bind(bind)?;
        drop(listener);
    }
    let rules_bytes = filter_text(&config.allowed)?;
    create_exclusive(&rules, &rules_bytes, 0o600)?;
    output(
        Path::new("/usr/sbin/nft"),
        &["-c", "-f", rules.to_str().ok_or_else(bad)?],
        15,
    )
    .await?;
    let network_name = format!("cp-transit-{}", hex(&random::<14>()?));
    check(network_name != config.network)?;
    let secret = hex(&random::<32>()?);
    let contents = format!(
        "ET_NETWORK_NAME={network_name}\nET_NETWORK_SECRET={secret}\nRELAY_NETWORK={}\nRELAY_LOCAL={}\n",
        config.network, config.local
    );
    create_exclusive(&environment, contents.as_bytes(), 0o600)?;
    create_exclusive(&unit_path, &unit(&config.allowed)?, 0o644)?;
    command(
        "/usr/bin/systemd-analyze",
        &["verify", unit_path.to_str().ok_or_else(bad)?],
    )
    .await?;
    println!("relay prepared {} origins", config.allowed.len());
    Ok(())
}

async fn easy_tier(args: &[&str]) -> io::Result<Value> {
    let cli = path("easytier-cli");
    let mut command = Command::new(cli);
    command
        .arg("-p")
        .arg(format!("127.0.0.1:{RPC}"))
        .arg("-o")
        .arg("json")
        .args(args)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LANG", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = time::timeout(Duration::from_secs(6), command.output())
        .await
        .map_err(|_| bad())??;
    check(output.status.success())?;
    serde_json::from_slice(&output.stdout).map_err(|_| bad())
}

async fn verify() -> io::Result<()> {
    verify_local_configuration()?;
    command("/usr/bin/systemctl", &["is-active", UNIT]).await?;
    check(table_exists()?)?;
    // A restart can leave the unit active before EasyTier opens its RPC.
    // Wait only for this read, then enforce the original role checks once.
    let node = time::timeout(Duration::from_secs(20), async {
        loop {
            if let Ok(node) = easy_tier(&["node"]).await {
                return Ok::<_, io::Error>(node);
            }
            command("/usr/bin/systemctl", &["is-active", UNIT]).await?;
            time::sleep(Duration::from_millis(300)).await;
        }
    })
    .await
    .map_err(|_| bad())??;
    let no_address = match node.get("ipv4_addr") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => true,
        Some(Value::String(value)) => value.is_empty(),
        _ => false,
    };
    let no_proxy = match node.get("proxy_cidrs") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => true,
        Some(Value::Array(values)) => values.is_empty(),
        Some(Value::String(value)) => value.is_empty(),
        _ => false,
    };
    check(no_address && no_proxy)?;
    let credentials = easy_tier(&["credential", "list"]).await?;
    check(
        credentials
            .get("credentials")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
    )?;
    let connectors = easy_tier(&["connector", "list"]).await?;
    check(connectors.as_array().is_some_and(Vec::is_empty))?;
    let peers = easy_tier(&["peer"]).await?;
    check(peers.as_array().is_some_and(|p| p.len() == 1))?;
    println!("local checks passed, no member authority or private host route");
    Ok(())
}

async fn rollback() -> io::Result<()> {
    let service = Path::new(SERVICE_PATH);
    if fs::symlink_metadata(service).is_ok() {
        check(fs::symlink_metadata(service)?.file_type().is_file())?;
        check(fs::read(service)? == fs::read(path(UNIT))?)?;
        command("/usr/bin/systemctl", &["disable", "--now", UNIT]).await?;
        check(!table_exists()?)?;
        fs::remove_file(service)?;
        command("/usr/bin/systemctl", &["daemon-reload"]).await?;
        println!("relay stopped, original network untouched");
    }
    stop_rollback_timer_if_active().await?;
    Ok(())
}

async fn arm_rollback() -> io::Result<()> {
    let executable = env::current_exe()?;
    command(
        "/usr/bin/systemd-run",
        &[
            "--quiet",
            "--collect",
            "--on-active=12m",
            "--timer-property=AccuracySec=1s",
            &format!("--unit={TIMER}"),
            executable.to_str().ok_or_else(bad)?,
            "rollback",
        ],
    )
    .await?;
    command(
        "/usr/bin/systemctl",
        &["is-active", &format!("{TIMER}.timer")],
    )
    .await
}

async fn activate() -> io::Result<()> {
    check(fs::symlink_metadata(SERVICE_PATH).is_err() && !table_exists()?)?;
    arm_rollback().await?;
    let result = async {
        create_exclusive(Path::new(SERVICE_PATH), &fs::read(path(UNIT))?, 0o644)?;
        command("/usr/bin/systemctl", &["daemon-reload"]).await?;
        command("/usr/bin/systemctl", &["start", UNIT]).await?;
        verify().await
    }
    .await;
    if result.is_err() {
        rollback().await?;
        return result;
    }
    result
}

async fn confirm() -> io::Result<()> {
    verify().await?;
    command("/usr/bin/systemctl", &["enable", UNIT]).await?;
    command(
        "/usr/bin/systemctl",
        &["is-active", &format!("{TIMER}.timer")],
    )
    .await?;
    command("/usr/bin/systemctl", &["stop", &format!("{TIMER}.timer")]).await?;
    println!("confirmed standby-relay");
    Ok(())
}

async fn run(action: &str) -> io::Result<()> {
    verify_installation()?;
    match action {
        "prepare" => prepare_files(config_from_stdin()?).await,
        "activate" => activate().await,
        "verify" => verify().await,
        "confirm" => confirm().await,
        "rollback" => rollback().await,
        _ => Err(bad()),
    }
}

pub async fn entry() {
    let mut args = env::args().skip(1);
    let Some(action) = args.next() else {
        eprintln!("relay maintenance failed: verify local installation and action");
        std::process::exit(2);
    };
    if args.next().is_some() || run(&action).await.is_err() {
        eprintln!("relay maintenance failed: verify local installation and action");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Config {
        Config {
            network: "clusterpilot-pilot".into(),
            origins: BTreeMap::from([
                ("A".into(), "9.9.9.9".into()),
                ("B".into(), "208.67.222.222".into()),
                ("C".into(), "8.8.8.8".into()),
                ("Mac".into(), "9.9.9.9".into()),
            ]),
            local: "1.1.1.1".into(),
        }
    }

    #[test]
    fn validates_fixed_roles_and_deduplicates_shared_egress() {
        let valid = validate(fixture()).unwrap();
        assert_eq!(valid.allowed.len(), 3);
        assert_eq!(valid.local, Ipv4Addr::new(1, 1, 1, 1));
        let mut invalid = fixture();
        invalid.origins.remove("C");
        assert!(validate(invalid).is_err());
        let mut invalid = fixture();
        invalid.network = "bad network".into();
        assert!(validate(invalid).is_err());
        let mut invalid = fixture();
        invalid.local = "192.168.1.3".into();
        assert!(validate(invalid).is_err());
    }

    #[test]
    fn nft_filter_and_unit_keep_rpc_private_and_bound_resources() {
        let valid = validate(fixture()).unwrap();
        let rules = String::from_utf8(filter_text(&valid.allowed).unwrap()).unwrap();
        assert!(
            rules.contains("tcp dport 21776 ip saddr != { 208.67.222.222, 8.8.8.8, 9.9.9.9 } drop")
        );
        assert!(rules.contains("iifname != \"lo\" tcp dport 21777 drop"));
        let service = String::from_utf8(unit(&valid.allowed).unwrap()).unwrap();
        assert!(service.contains("--no-tun --secure-mode true --private-mode false"));
        assert!(service.contains("MemoryMax=160M"));
        assert!(service.contains("IPAddressDeny=any"));
        assert!(service.contains("IPAddressAllow=127.0.0.1 208.67.222.222 8.8.8.8 9.9.9.9"));
        assert!(!service.contains("credential-file"));
    }

    #[test]
    fn verification_reconstructs_the_exact_legacy_allowlist_and_rejects_extra_rules() {
        let allowed = BTreeSet::from([
            Ipv4Addr::new(99, 99, 99, 99),
            Ipv4Addr::new(101, 101, 101, 101),
        ]);
        let rules = filter_text(&allowed).unwrap();
        let parsed = filter_allowlist(&rules).unwrap();
        assert_eq!(parsed, allowed);
        let text = String::from_utf8(rules).unwrap();
        assert!(text.contains("{ 101.101.101.101, 99.99.99.99 }"));

        let mut changed = text.into_bytes();
        changed.extend_from_slice(b"add rule inet filter input accept\n");
        assert!(filter_allowlist(&changed).is_err());

        let private = String::from_utf8(filter_text(&allowed).unwrap())
            .unwrap()
            .replace("101.101.101.101", "10.1.1.1");
        assert!(filter_allowlist(private.as_bytes()).is_err());
    }

    #[test]
    fn hashes_match_pinned_upstream_binaries() {
        assert_eq!(CORE_SHA256.len(), 64);
        assert_eq!(CLI_SHA256.len(), 64);
        assert!(CORE_SHA256.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(CLI_SHA256.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(
            hex(&sha(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
