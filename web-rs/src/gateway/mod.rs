//! Browser, authenticated device reports and local control are distinct protocols.
mod owner;
mod passkey;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
pub(crate) fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut out = [0; N];
    SystemRandom::new()
        .fill(&mut out)
        .map_err(|_| io::Error::other("entropy unavailable"))?;
    Ok(out)
}
pub(crate) fn sha(data: &[u8]) -> [u8; 32] {
    digest::digest(&digest::SHA256, data)
        .as_ref()
        .try_into()
        .unwrap()
}
pub(crate) fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| io::Error::other("no parent"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    File::open(parent)?.sync_all()
}
pub(crate) fn read(path: &Path, limit: u64, mask: u32) -> io::Result<Vec<u8>> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)?;
    let meta = f.metadata()?;
    if !meta.is_file() || meta.mode() & mask != 0 || meta.len() > limit {
        return Err(io::Error::other("invalid file"));
    }
    let mut buf = Vec::new();
    f.take(limit + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 != meta.len() {
        return Err(io::Error::other("file changed"));
    }
    Ok(buf)
}
mod http;
mod server;
pub use server::run;
mod network;
#[cfg(test)]
mod network_tests;
mod publications;
mod removal;
mod roster;
#[cfg(test)]
mod tests;
