use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::Stdio,
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::{io::AsyncReadExt, process::Command, time};

const EASYTIER_CLI: &str = "/opt/clusterpilot/bin/easytier-cli";
const SNAPSHOT: &str = "/run/clusterpilot-peers/list.json";
const MAX_BYTES: usize = 65536;

#[derive(Deserialize, serde::Serialize)]
struct Peer {
    ipv4: String,
    cost: String,
}

fn bad() -> io::Error {
    io::Error::other("invalid peer snapshot")
}

fn project(raw: &[u8]) -> io::Result<Vec<u8>> {
    if raw.len() > MAX_BYTES {
        return Err(bad());
    }
    let peers: Vec<Peer> = serde_json::from_slice(raw).map_err(|_| bad())?;
    if peers
        .iter()
        .any(|peer| peer.ipv4.len() > 128 || peer.cost.len() > 64)
    {
        return Err(bad());
    }
    let mut projected = serde_json::to_vec(&peers).map_err(|_| bad())?;
    projected.push(b'\n');
    Ok(projected)
}

fn publish(path: &Path, raw: &[u8]) -> io::Result<()> {
    let bytes = project(raw)?;
    let parent = path.parent().ok_or_else(bad)?;
    let temp = NamedTempFile::new_in(parent)?;
    temp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o640))?;
    let mut file = temp.reopen()?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    File::open(parent)?.sync_all()
}

pub async fn run() -> io::Result<()> {
    let mut child = Command::new(EASYTIER_CLI)
        .args(["-n", "clusterpilot", "-o", "json", "peer"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let raw = time::timeout(Duration::from_secs(3), async {
        let mut raw = Vec::new();
        child
            .stdout
            .take()
            .ok_or_else(bad)?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut raw)
            .await?;
        if raw.len() > MAX_BYTES || !child.wait().await?.success() {
            return Err(bad());
        }
        Ok(raw)
    })
    .await
    .map_err(|_| bad())??;
    publish(Path::new(SNAPSHOT), &raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_keeps_only_fields_used_by_the_owner_page() {
        let input =
            br#"[{"ipv4":"10.247.63.2/24","cost":"p2p","hostname":"private","peer_id":"secret"}]"#;
        assert_eq!(
            project(input).unwrap(),
            b"[{\"ipv4\":\"10.247.63.2/24\",\"cost\":\"p2p\"}]\n"
        );
    }

    #[test]
    fn malformed_or_oversized_snapshots_are_rejected() {
        assert!(project(br#"{"ipv4":"10.247.63.2","cost":"p2p"}"#).is_err());
        assert!(project(br#"[{"ipv4":"10.247.63.2"}]"#).is_err());
        assert!(project(&vec![b' '; MAX_BYTES + 1]).is_err());
    }

    #[test]
    fn published_snapshot_replaces_atomically_with_restricted_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.json");
        fs::write(&path, b"old").unwrap();
        publish(
            &path,
            br#"[{"ipv4":"10.247.63.2/24","cost":"relay(2)","hostname":"private"}]"#,
        )
        .unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            b"[{\"ipv4\":\"10.247.63.2/24\",\"cost\":\"relay(2)\"}]\n"
        );
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }
}
