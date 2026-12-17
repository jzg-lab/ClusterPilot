//! Small, separately started service roles. No network listener and no
//! caller-supplied command line for child processes.
use crate::{
    membership::{Member, Policy, RuntimeList},
    now,
    support::*,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::{Instant, sleep, timeout},
};
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(all(test, not(target_os = "linux")), allow(dead_code))]
mod admission_release;
mod bootstrap;
mod bootstrap_install;
mod device;
mod device_release;
mod guard;
mod monitor;
mod source;
#[cfg(target_os = "linux")]
pub use admission_release::run as admission_release;
pub use bootstrap::prepare;
pub use bootstrap_install::install_member;
pub use device::{publish, status};
pub use device_release::{device_release, listener_release};
pub use guard::guard;
pub use monitor::monitor;
pub use source::source;
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid state or evidence")
}
fn check(valid: bool) -> io::Result<()> {
    if valid { Ok(()) } else { Err(invalid()) }
}
fn file(path: &Path) -> io::Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)?;
    let m = f.metadata()?;
    check(m.is_file() && m.nlink() == 1 && m.mode() & 0o022 == 0)?;
    Ok(f)
}
fn read(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let f = file(path)?;
    let mut raw = vec![];
    f.take(max + 1).read_to_end(&mut raw)?;
    check(raw.len() <= max as usize)?;
    Ok(raw)
}
fn small(path: &Path) -> io::Result<Value> {
    Ok(serde_json::from_slice(&read(path, 8192)?)?)
}
fn atomic(path: &Path, data: &[u8], mode: u32) -> io::Result<()> {
    let dir = path.parent().ok_or_else(invalid)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data)?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode))?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    File::open(dir)?.sync_all()
}
fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        v => v,
    }
}
fn command(bin: &Path) -> Command {
    let mut c = Command::new(bin);
    c.env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LANG", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    c
}
async fn run(bin: &Path, args: &[&str], data: &[u8], secs: u64) -> io::Result<Vec<u8>> {
    timeout(Duration::from_secs(secs), async {
        let mut child = command(bin)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or_else(invalid)?
            .write_all(data)
            .await?;
        let mut output = vec![];
        child
            .stdout
            .take()
            .ok_or_else(invalid)?
            .take(1048577)
            .read_to_end(&mut output)
            .await?;
        if output.len() > 1048576 || !child.wait().await?.success() {
            return Err(io::Error::other("service unavailable"));
        }
        Ok(output)
    })
    .await?
}
fn as_str(p: &Path) -> io::Result<&str> {
    p.to_str().ok_or_else(invalid)
}
fn lock(dir: &Path) -> io::Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::DIRECTORY | rustix::fs::OFlags::NOFOLLOW).bits() as i32)
        .open(dir)?;
    f.try_lock().map_err(io::Error::from)?;
    Ok(f)
}
fn root() -> bool {
    rustix::process::geteuid().is_root()
}
fn env(name: &str) -> io::Result<String> {
    std::env::var(name)
        .ok()
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)
}
fn restrict() {
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
}
fn private(p: &Path) -> io::Result<()> {
    let m = p.symlink_metadata()?;
    check(m.is_dir() && m.mode() & 0o077 == 0)
}
