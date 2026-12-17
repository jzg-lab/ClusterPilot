use super::*;
use serde::de::DeserializeOwned;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
pub fn private(path: &Path) -> Result<()> {
    let m = path.symlink_metadata()?;
    if !m.is_dir() || m.mode() & 0o077 != 0 || m.uid() != rustix::process::geteuid().as_raw() {
        return Err(bad("expected a private directory owned by this account"));
    }
    Ok(())
}
pub fn exists(path: &Path) -> bool {
    !matches!(path.symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
}
pub fn read(path: &Path, max: u64) -> Result<Vec<u8>> {
    let st = path.symlink_metadata()?;
    if !st.is_file() || st.len() > max {
        return Err(bad("expected bounded regular file"));
    }
    let f = File::open(path)?;
    let m = f.metadata()?;
    if !m.is_file() || m.ino() != st.ino() || m.dev() != st.dev() {
        return Err(bad("file changed while opening"));
    }
    let mut b = Vec::with_capacity(st.len() as usize);
    f.take(max + 1).read_to_end(&mut b)?;
    if b.len() as u64 != st.len() {
        return Err(bad("file changed while reading"));
    }
    Ok(b)
}
pub fn load<T: DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_slice(&read(path, 4 << 20)?).map_err(|_| bad("invalid data format"))
}
pub fn parent(p: &Path) -> &Path {
    p.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
pub fn sync(path: &Path) -> Result<()> {
    File::open(path)?.sync_all()
}
pub fn write(p: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(parent(p))?;
    file.write_all(bytes)?;
    file.as_file()
        .set_permissions(fs::Permissions::from_mode(mode))?;
    file.as_file().sync_all()?;
    file.persist(p).map_err(|e| e.error)?;
    sync(parent(p))
}
pub fn save(p: &Path, v: &impl Serialize) -> Result<()> {
    write(p, &serde_json::to_vec(v)?, 0o600)
}
pub fn publish(p: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(parent(p))?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(p).map_err(|e| e.error)?;
    sync(parent(p))
}
pub fn lock(p: &Path) -> Result<File> {
    let f = OpenOptions::new()
        .write(true)
        .read(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(p)?;
    f.try_lock().map_err(|e| match e {
        std::fs::TryLockError::WouldBlock => std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "operation already in progress",
        ),
        std::fs::TryLockError::Error(e) => e,
    })?;
    Ok(f)
}
pub fn busy(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::WouldBlock
}
pub fn remove(p: &Path) -> Result<()> {
    match fs::remove_file(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}
impl App {
    pub fn running(&self) -> Result<bool> {
        match lock(&self.root.join("service.lock")) {
            Ok(_) => Ok(false),
            Err(e) if busy(&e) => Ok(true),
            Err(e) => Err(e),
        }
    }
    pub fn audit(&self, action: &str, result: &Value) -> Result<()> {
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(self.root.join("events.jsonl"))?;
        let mut data = serde_json::to_vec(&json!({"action":action,"at":now(),"result":result}))?;
        data.push(b'\n');
        file.write_all(&data)?;
        file.sync_all()
    }
}
