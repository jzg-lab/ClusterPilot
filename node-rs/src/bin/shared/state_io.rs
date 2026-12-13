//! Atomic writes and bounded input for local, private identity stores.
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

const MAX_FILE: u64 = 4 * 1024 * 1024;
pub(crate) type Result<T> = io::Result<T>;

pub(crate) fn bad(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
pub(crate) fn id(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}
pub(crate) fn key(s: &str) -> Result<[u8; 32]> {
    let k: [u8; 32] = STANDARD
        .decode(s)
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| bad("invalid public key"))?;
    if k == [0; 32] {
        return Err(bad("empty public key"));
    }
    Ok(k)
}
pub(crate) fn read(path: &Path) -> Result<Vec<u8>> {
    bounded(File::open(path)?)
}
pub(crate) fn bounded(input: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(bad("file too large"));
    }
    Ok(bytes)
}
pub(crate) fn decode<T: DeserializeOwned>(path: &Path) -> Result<T> {
    // Do not include raw values from invalid input in stderr.
    serde_json::from_slice(&read(path)?).map_err(|_| bad("unexpected schema or invalid JSON"))
}
pub(crate) fn put(path: &Path, data: &[u8]) -> Result<()> {
    if data.len() as u64 > MAX_FILE {
        return Err(bad("output too large"));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut nonce = [0; 16];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| bad("randomness unavailable"))?;
    let tmp = parent.join(format!(".{:032x}.pending", u128::from_be_bytes(nonce)));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        File::open(parent)?.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
pub(crate) fn write_json(path: &Path, data: &impl Serialize) -> Result<()> {
    put(path, &serde_json::to_vec(data)?)
}
