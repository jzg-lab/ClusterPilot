//! Separate, root-only helpers. No web route calls these functions. The public
//! projector has no access to the private network environment in its unit.
use crate::{
    gateway::read,
    mesh::{admission::*, *},
};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{self, IsTerminal, Read, Write},
    net::Ipv4Addr,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    process::Command,
    time::{sleep, timeout},
};
use zeroize::Zeroizing;
fn root() -> io::Result<()> {
    if !rustix::process::geteuid().is_root() || std::env::args_os().count() != 1 {
        return Err(bad());
    }
    Ok(())
}
fn private(path: &Path) -> io::Result<Vec<u8>> {
    if path.symlink_metadata()?.uid() != 0 {
        return Err(bad());
    }
    read(path, 6000, 0o077)
}
fn project(source: &Path, target: &Path, owner: &Path, pin: &str) -> io::Result<()> {
    let raw = private(source)?;
    if !Publication::parse(&raw)?.valid(pin, now() / 1000) {
        return Err(bad());
    }
    let dir = owner.symlink_metadata()?;
    if !dir.is_dir()
        || dir.mode() & 0o777 != 0o700
        || dir.uid() != dir.gid()
        || matches!(dir.uid(), 0 | 65534)
    {
        return Err(bad());
    }
    if let Ok(meta) = target.symlink_metadata()
        && meta.mode() & 0o777 == 0o640
        && meta.gid() == dir.gid()
        && read(target, 6000, 0o037).ok() == Some(raw.clone())
    {
        return Ok(());
    }
    let parent = target.parent().ok_or_else(bad)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(&raw)?;
    rustix::fs::fchown(
        tmp.as_file(),
        None,
        Some(rustix::process::Gid::from_raw(dir.gid())),
    )?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o640))?;
    tmp.as_file().sync_all()?;
    tmp.persist(target).map_err(|e| e.error)?;
    File::open(parent)?.sync_all()
}
pub async fn publication() -> io::Result<()> {
    root()?;
    let creds = PathBuf::from(std::env::var_os("CREDENTIALS_DIRECTORY").ok_or_else(bad)?);
    if !creds.is_absolute() {
        return Err(bad());
    }
    let pin = String::from_utf8(read(&creds.join("public"), 256, 0o022)?).map_err(|_| bad())?;
    let pin = pin.trim();
    if !valid_key(pin) {
        return Err(bad());
    }
    let source = Path::new("/var/lib/clusterpilot-admission-monitor/current.signed");
    let target = Path::new("/run/clusterpilot-publication/approved.signed");
    let owner = Path::new("/run/clusterpilot-web");
    loop {
        if project(source, target, owner, pin).is_err()
            && let Err(e) = fs::remove_file(target)
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e);
        }
        sleep(Duration::from_secs(3)).await;
    }
}
#[derive(Deserialize)]
struct Config {
    network: String,
    ip: Ipv4Addr,
    relay: Ipv4Addr,
    port: u16,
}
fn assignment(conf: Config, registry: &Registry, code: &str, t: i64) -> io::Result<Assignment> {
    let id = keys(code)?.id;
    let (i, entry) = registry
        .entries
        .iter()
        .enumerate()
        .find(|(_, e)| e.code == code && e.id == id && e.mode == "enabled")
        .ok_or_else(bad)?;
    if conf.port != 21776 || !conf.ip.is_private() || entry.changed_at_ms > t + 1000 || i >= 16 {
        return Err(bad());
    }
    let mut bytes = conf.ip.octets();
    bytes[3] = 224 + i as u8;
    let address = Ipv4Addr::from(bytes);
    if address == conf.ip {
        return Err(bad());
    }
    let relay = if entry.host == "Mac" {
        "127.0.0.1:27462".into()
    } else {
        format!("{}:21776", conf.relay)
    };
    Ok(Assignment {
        id,
        relay,
        network: conf.network,
        address: address.to_string(),
        revision: entry.revision,
        issued: t / 1000,
        authority: String::new(),
        pin: String::new(),
    })
}
fn authority(env: &[u8], network: &str) -> io::Result<String> {
    let mut name = None;
    let mut secret = None;
    for line in std::str::from_utf8(env).map_err(|_| bad())?.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.split_once('=') {
            Some(("ET_NETWORK_NAME", v)) if name.is_none() => name = Some(v),
            Some(("ET_NETWORK_SECRET", v)) if secret.is_none() => secret = Some(v),
            _ => return Err(bad()),
        }
    }
    if name != Some(network) {
        return Err(bad());
    }
    Ok(secret.ok_or_else(bad)?.to_owned())
}
pub async fn provision() -> io::Result<()> {
    root()?;
    if io::stdout().is_terminal() {
        return Err(bad());
    }
    let mut code = String::new();
    io::stdin().take(129).read_to_string(&mut code)?;
    if code.len() > 128 {
        return Err(bad());
    }
    let code = code.trim();
    let path = Path::new("/var/lib/clusterpilot-web/publishers.json");
    let dir = Path::new("/var/lib/clusterpilot-admission-monitor");
    let registry = Registry::load(path)?;
    let mut a = assignment(
        serde_json::from_slice(&private(&dir.join("publisher.json"))?)?,
        &registry,
        code,
        now(),
    )?;
    let peers = timeout(
        Duration::from_secs(4),
        Command::new("/opt/clusterpilot/bin/easytier-cli")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C")
            .args(["-p", "127.0.0.1:15888", "-o", "json", "peer"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await??;
    if !peers.status.success() || peers.stdout.len() > 131072 {
        return Err(bad());
    }
    let peers: Vec<serde_json::Value> = serde_json::from_slice(&peers.stdout)?;
    if peers.len() < 2
        || !peers.iter().any(|p| p["cost"] == "Local")
        || peers.iter().any(|p| {
            p["ipv4"]
                .as_str()
                .is_some_and(|ip| ip.split('/').next() == Some(&a.address))
        })
    {
        return Err(bad());
    }
    a.pin = String::from_utf8(read(&dir.join("signer/public.key"), 256, 0o022)?)
        .map_err(|_| bad())?
        .trim()
        .into();
    let signed = Publication::parse(&private(&dir.join("current.signed"))?)?;
    if !signed.valid(&a.pin, now() / 1000)
        || signed.policy.network != a.network
        || !matches!(dir.join("blocked").symlink_metadata(),Err(e) if e.kind()==io::ErrorKind::NotFound)
    {
        return Err(bad());
    }
    let credentials = Zeroizing::new(private(Path::new("/etc/clusterpilot/easytier.env"))?);
    a.authority = authority(&credentials, &a.network)?;
    if Registry::load(path)? != registry {
        return Err(bad());
    }
    io::stdout().write_all(&a.seal(code)?)
}
