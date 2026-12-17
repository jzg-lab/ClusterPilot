//! The local caller's ACL is independent of network and target grants.
//! Old configurations remain readable until this journal opts into a version.
use super::*;
use crate::state_io::write_json;
use std::{fs, io, os::unix::fs::MetadataExt, time::Instant};

pub(super) fn scope(cfg: &Config) -> Result<String> {
    for a in cfg.agents.values() {
        if a.expires_unix.is_some_and(|end| {
            cfg.policy_version == 0 || end <= 0 || end > crate::now() + 7 * 86400
        }) {
            return Err(bad("source expiry needs a version and at most seven days"));
        }
    }
    // The configured address and the pinned CA are bound to the target.
    // A network_binding still follows signed address changes automatically.
    Ok(sha(&serde_json::to_vec(&(
        &cfg.source,
        &cfg.nodes,
        &cfg.agents,
        &cfg.inventory_token_file,
    ))?))
}

pub(super) fn fingerprint(
    scope: String,
    nodes: &BTreeMap<String, Node>,
    agents: &BTreeMap<String, Agent>,
    inventory: Option<&str>,
) -> Result<String> {
    let targets: Vec<_> = nodes
        .iter()
        .map(|(name, node)| {
            (
                name,
                &node.endpoint.trust_digest,
                &node.identities,
                &node.token,
            )
        })
        .collect();
    let subjects: Vec<_> = agents.iter().map(|(name, a)| (name, &a.token)).collect();
    // Only the combined digest leaves memory.
    Ok(sha(&serde_json::to_vec(&(
        scope, targets, subjects, inventory,
    ))?))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    source: String,
    version: u64,
    digest: String,
    observed_unix: i64,
}

pub(super) struct Policy {
    pub version: u64,
    started: Instant,
    start_time: i64,
    path: PathBuf,
    record: Mutex<Record>,
}

impl Policy {
    // The caller already holds the audit file's exclusive writer lock.
    pub fn open(
        journal: &Path,
        source: &str,
        version: u64,
        digest: &str,
        floor: u64,
    ) -> Result<Self> {
        let mut path = journal.as_os_str().to_owned();
        path.push(".source-policy");
        let path = PathBuf::from(path);
        let now = crate::now();
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o077 != 0 {
                    return Err(bad("expected private source policy state"));
                }
                let old: Record = decode(&path)?;
                if old.source != source
                    || old.version == 0
                    || old.version < floor
                    || old.version > version
                    || (old.version == version && old.digest != digest)
                    || unhex::<32>(&old.digest).is_err()
                    || old.observed_unix <= 0
                    || now < old.observed_unix
                {
                    return Err(bad("source policy conflict, rollback or clock regression"));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && floor == 0 => (),
            Err(e) => return Err(e),
        }
        let record = Record {
            source: source.to_owned(),
            version,
            digest: digest.to_owned(),
            observed_unix: now,
        };
        if version > 0 {
            write_json(&path, &record)?;
        }
        Ok(Self {
            version,
            started: Instant::now(),
            start_time: now,
            path,
            record: Mutex::new(record),
        })
    }
    pub fn check_time(&self) -> Result<()> {
        if self.version == 0 {
            return Ok(());
        }
        let mut record = self
            .record
            .lock()
            .map_err(|_| bad("source clock unavailable"))?;
        let now = crate::now();
        if now < record.observed_unix
            || now + 1 < self.start_time + self.started.elapsed().as_secs() as i64
        {
            return Err(bad("source clock regression"));
        }
        if now > record.observed_unix {
            let prior = record.observed_unix;
            record.observed_unix = now;
            if let Err(error) = write_json(&self.path, &*record) {
                record.observed_unix = prior;
                return Err(error);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn time_and_version_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal");
        let open = |v, f| Policy::open(&path, "Studio", v, &"a".repeat(64), f);
        assert!(open(0, 0).is_ok());
        let p = open(3, 0).unwrap();
        assert!(open(0, 0).is_err() && open(2, 2).is_err() && open(3, 4).is_err());
        assert!(Policy::open(&path, "Studio", 3, &"b".repeat(64), 3).is_err());
        let mut record = p.record.lock().unwrap();
        record.observed_unix += 3600;
        write_json(&p.path, &*record).unwrap();
        drop(record);
        assert!(p.check_time().is_err() && open(4, 3).is_err());
        fs::remove_file(p.path).unwrap();
        assert!(open(0, 3).is_err());
    }
}
