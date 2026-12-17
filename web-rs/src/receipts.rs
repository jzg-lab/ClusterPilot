//! One-shot, read-only projection. The web process does not open this ledger.
use crate::ui::{clean_history_row, now_unix};
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Receipt {
    role: String,
    source: String,
    node: String,
    request_id: String,
    agent: String,
    action: String,
    result: String,
    at: Option<String>,
    version: Option<u64>,
    sampled_at: Option<String>,
    sample_digest: Option<String>,
}
#[derive(Default)]
struct Pair {
    source: Option<Receipt>,
    target: Option<Receipt>,
    conflict: bool,
}
impl Receipt {
    fn empty(&self) -> bool {
        self.sampled_at.is_none() && self.sample_digest.is_none()
    }
    fn sample(&self) -> bool {
        self.sampled_at
            .as_deref()
            .is_some_and(crate::ui::valid_stamp)
            && self.sample_digest.as_ref().is_some_and(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            })
    }
}
impl Pair {
    fn state(&self) -> &'static str {
        if self.conflict {
            return "conflicting_records";
        }
        let Some(l) = &self.source else {
            return "source_missing";
        };
        let Some(r) = &self.target else {
            return "target_missing";
        };
        if l.agent != r.agent || l.action != r.action {
            return "identity_mismatch";
        }
        if l.result == "unreachable" && l.empty() {
            if r.result == "request_expired" && r.empty() {
                return "expired_at_target";
            }
            if r.result == "ok" && r.sample() {
                return "sample_not_received";
            }
        }
        if l.result != r.result {
            return "different_outcomes";
        }
        match l.result.as_str() {
            "ok" => {
                if l.sample() && l.sample_digest == r.sample_digest && l.sampled_at == r.sampled_at
                {
                    "matching_sample"
                } else {
                    "sample_mismatch"
                }
            }
            "forbidden"
            | "read_window_expired"
            | "read_window_missing"
            | "read_window_withdrawn"
            | "clock_uncertain"
            | "request_expired"
                if l.empty() && r.empty() =>
            {
                "matching_refusal"
            }
            _ => "needs_review",
        }
    }
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid receipt")
}
fn project(db: &Connection) -> Result<Value, Box<dyn std::error::Error>> {
    let mut query =
        db.prepare("SELECT event FROM receipts WHERE source='B' AND target='C' ORDER BY event")?;
    let mut groups: BTreeMap<String, Pair> = BTreeMap::new();
    for event in query.query_map([], |row| row.get::<_, String>(0))? {
        let r: Receipt = serde_json::from_str(&event?)?;
        if r.source != "B"
            || r.node != "C"
            || r.agent != "observer"
            || !matches!(r.action.as_str(), "hostname" | "resources")
        {
            continue;
        }
        let group = groups.entry(r.request_id.clone()).or_default();
        let slot = match r.role.as_str() {
            "source" => &mut group.source,
            "target" => &mut group.target,
            _ => return Err(invalid().into()),
        };
        if let Some(old) = slot {
            group.conflict |= *old != r
        } else {
            *slot = Some(r)
        }
    }
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    for (id, pair) in groups {
        let state = pair.state();
        let r = pair
            .source
            .as_ref()
            .or(pair.target.as_ref())
            .ok_or_else(invalid)?;
        let row = json!({"action":r.action,"request_id":id,"state":state,
            "recorded_at":r.at,"target_version":pair.target.as_ref().and_then(|x|x.version),
            "sampled_at":if state=="matching_sample"{r.sampled_at.as_ref()}else{None}});
        rows.push(clean_history_row(&row, &mut seen).ok_or_else(invalid)?);
    }
    rows.sort_unstable_by(|a, b| {
        b["recorded_at"]
            .as_str()
            .cmp(&a["recorded_at"].as_str())
            .then_with(|| b["request_id"].as_str().cmp(&a["request_id"].as_str()))
    });
    rows.truncate(40);
    Ok(json!({"source":"B","agent":"observer","target":"C","generated_at":now_unix(),"rows":rows}))
}
pub fn history(path: &Path) -> Result<Value, Box<dyn std::error::Error>> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    project(&db)
}

pub fn validate_export(report: &Value) -> io::Result<usize> {
    if report["source"] != "B"
        || report["target"] != "C"
        || report["agent"] != "observer"
        || report["rows"].as_array().is_none_or(|rows| rows.len() > 40)
    {
        return Err(invalid());
    }
    Ok(report["rows"].as_array().map_or(0, Vec::len))
}

fn validate_published(report: &Value, published: &Value) -> io::Result<usize> {
    let rows = validate_export(report)?;
    validate_export(published)?;
    if report["source"] != published["source"]
        || report["target"] != published["target"]
        || report["agent"] != published["agent"]
        || report["rows"] != published["rows"]
    {
        return Err(invalid());
    }
    Ok(rows)
}

fn require_regular(
    path: &Path,
    owner: Option<u32>,
    group: Option<u32>,
    mode: u32,
) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || meta.nlink() != 1
        || owner.is_some_and(|uid| meta.uid() != uid)
        || group.is_some_and(|gid| meta.gid() != gid)
        || meta.mode() & 0o777 != mode
    {
        return Err(invalid());
    }
    Ok(())
}

fn read_published(path: &Path, group: u32) -> io::Result<Vec<u8>> {
    require_regular(path, Some(0), Some(group), 0o640)?;
    let meta = path.symlink_metadata()?;
    if meta.len() > 64 * 1024 {
        return Err(invalid());
    }
    fs::read(path)
}

fn trusted_directory(path: &Path) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir()
        || meta.file_type().is_symlink()
        || meta.uid() != 0
        || meta.mode() & 0o022 != 0
        || path.canonicalize()? != path
    {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn agent_group() -> io::Result<u32> {
    Ok(agent_account()?.1)
}

pub(super) fn agent_account() -> io::Result<(u32, u32)> {
    let passwd = fs::read_to_string("/etc/passwd")?;
    let mut accounts = passwd.lines().filter_map(|line| {
        let fields = line.split(':').collect::<Vec<_>>();
        (fields.len() == 7 && fields[0] == "cp-agent").then_some(fields)
    });
    let account = accounts.next().ok_or_else(invalid)?;
    if accounts.next().is_some() {
        return Err(invalid());
    }
    let uid = account[2].parse::<u32>().map_err(|_| invalid())?;
    let gid = account[3].parse::<u32>().map_err(|_| invalid())?;
    if uid == 0 || gid == 0 {
        return Err(invalid());
    }
    Ok((uid, gid))
}

fn runtime_paths(ledger: &Path) -> io::Result<(PathBuf, PathBuf, u32)> {
    if !rustix::process::geteuid().is_root()
        || std::env::current_exe()?.parent()
            != Some(Path::new("/opt/clusterpilot-releases/20261216-r12-globe2"))
    {
        return Err(invalid());
    }
    let releases = Path::new("/opt/clusterpilot-releases");
    let controller = releases.join("20261213-r7");
    let owner_release = releases.join("20261213-r4");
    for path in [releases, controller.as_path(), owner_release.as_path()] {
        trusted_directory(path)?;
    }
    require_regular(
        Path::new("/var/lib/clusterpilot-web/owner.json"),
        None,
        None,
        0o600,
    )?;
    require_regular(ledger, None, None, 0o600)?;
    Ok((controller, owner_release, agent_group()?))
}

/// Confirm that the restricted ledger matches the projection visible to the owner.
pub fn verify(report: &Value, ledger: &Path) -> io::Result<usize> {
    let (_, owner_release, group) = runtime_paths(ledger)?;
    let published_path = owner_release.join("owner-receipts.json");
    let published = serde_json::from_slice(&read_published(&published_path, group)?)?;
    validate_published(report, &published)
}

fn verify_web_release() -> io::Result<()> {
    let executable = std::env::current_exe()?;
    let maintenance = executable
        .parent()
        .ok_or_else(invalid)?
        .join("clusterpilot-web-maintenance");
    let output = Command::new(maintenance)
        .arg("verify")
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LANG", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(invalid());
    }
    Ok(())
}

pub fn verify_current(ledger: &Path) -> io::Result<usize> {
    runtime_paths(ledger)?;
    verify_web_release()?;
    let report = history(ledger).map_err(|_| invalid())?;
    verify(&report, ledger)
}

pub fn publish_current(ledger: &Path) -> io::Result<usize> {
    let (controller, dir, gid) = runtime_paths(ledger)?;
    let lock = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::DIRECTORY | rustix::fs::OFlags::NOFOLLOW).bits() as i32)
        .open(&controller)?;
    trusted_directory(&controller)?;
    let opened = lock.metadata()?;
    let current = controller.symlink_metadata()?;
    if opened.dev() != current.dev() || opened.ino() != current.ino() {
        return Err(invalid());
    }
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive)
        .map_err(|_| invalid())?;
    verify_web_release()?;
    publish_to(ledger, &dir, gid)
}

pub(super) fn publish_to(ledger: &Path, dir: &Path, gid: u32) -> io::Result<usize> {
    require_regular(ledger, None, None, 0o600)?;
    trusted_directory(dir)?;
    let report = history(ledger).map_err(|_| invalid())?;
    let rows = validate_export(&report)?;
    let mut raw = serde_json::to_vec(&report).map_err(|_| invalid())?;
    raw.push(b'\n');
    if raw.len() > 64 * 1024 {
        return Err(invalid());
    }
    let path = dir.join("owner-receipts.json");
    match path.symlink_metadata() {
        Ok(meta)
            if meta.is_file()
                && !meta.file_type().is_symlink()
                && meta.nlink() == 1
                && meta.uid() == 0
                && meta.gid() == gid
                && meta.mode() & 0o777 == 0o640 => {}
        Ok(_) => return Err(invalid()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut pending = tempfile::NamedTempFile::new_in(dir)?;
    pending.write_all(&raw)?;
    rustix::fs::fchown(
        pending.as_file(),
        Some(rustix::process::Uid::from_raw(0)),
        Some(rustix::process::Gid::from_raw(gid)),
    )?;
    pending
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o640))?;
    pending.as_file().sync_all()?;
    pending.persist(&path).map_err(|error| error.error)?;
    File::open(dir)?.sync_all()?;
    Ok(rows)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_read_only_export_and_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("records.sqlite3");
        assert!(history(&file).is_err() && !file.exists());
        let db = Connection::open(&file).unwrap();
        db.execute(
            "CREATE TABLE receipts(source TEXT, target TEXT, event TEXT)",
            [],
        )
        .unwrap();
        let stamp = "2026-12-16T04:40:01.000000000Z";
        let mut row = json!({"request_id":"a".repeat(32),"source":"B","node":"C","role":"source","agent":"observer","action":"resources","result":"ok","at":stamp,"sampled_at":stamp,"version":3,"sample_digest":"b".repeat(64)});
        let add = |r: &Value| {
            db.execute("INSERT INTO receipts VALUES ('B','C',?)", [r.to_string()])
                .unwrap();
        };
        add(&row);
        assert_eq!(
            history(&file).unwrap()["rows"][0]["state"],
            "target_missing"
        );
        row["role"] = json!("target");
        add(&row);
        let h = history(&file).unwrap();
        assert_eq!(h["rows"][0]["state"], "matching_sample");
        assert!(!h.to_string().contains("digest"));
        row["version"] = json!(4);
        add(&row);
        assert_eq!(
            history(&file).unwrap()["rows"][0]["state"],
            "conflicting_records"
        );
        row["agent"] = json!("elsewhere");
        row["request_id"] = json!("c".repeat(32));
        add(&row);
        assert_eq!(history(&file).unwrap()["rows"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn published_projection_matches_scoped_rows() {
        let current = json!({"source":"B","agent":"observer","target":"C","generated_at":"one","rows":[{"request_id":"a".repeat(32),"state":"matching_sample"}]});
        let mut published = current.clone();
        published["generated_at"] = json!("two");
        assert_eq!(validate_published(&current, &published).unwrap(), 1);
        published["rows"][0]["state"] = json!("needs_review");
        assert!(validate_published(&current, &published).is_err());
    }
}
