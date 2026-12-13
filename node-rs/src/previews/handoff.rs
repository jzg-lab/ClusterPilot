//! Read-only, local evidence for the preview experiment. Never removes a
//! member or signs off on network, project, authorization or failure domains.
use super::{
    MAX_BYTES, MAX_JOBS, PROJECT, Receipt, hex_digest, invalid, limited, lower_hex, millis,
};
use serde_json::json;
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

pub(super) fn private_dir(path: &Path) -> io::Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_dir() || m.permissions().mode() & 0o077 != 0 {
        return Err(invalid("private preview directory required"));
    }
    Ok(m)
}

pub(super) fn regular(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(invalid("independent regular file required"));
    }
    limited(path.to_path_buf(), max)
}

fn matching_copy(receipt: &Receipt, backup: &Path) -> io::Result<()> {
    let id = &receipt.task_id;
    let copy: Receipt =
        serde_json::from_slice(&regular(&backup.join(format!("{id}.json")), 8192)?)?;
    let data = regular(&backup.join(format!("{id}.html")), MAX_BYTES)?;
    if &copy != receipt
        || receipt.size != Some(data.len())
        || receipt.sha256 != Some(hex_digest(&data))
    {
        return Err(invalid("archive does not match the final receipt"));
    }
    Ok(())
}

const REVIEW_MS: i64 = 30_000;

fn review_time(expected: Option<&str>, now: i64) -> io::Result<i64> {
    let Some(token) = expected else {
        return Ok(now);
    };
    let observed = token
        .split_once('.')
        .filter(|(t, h)| lower_hex(t, 16) && lower_hex(h, 64))
        .and_then(|(t, _)| i64::from_str_radix(t, 16).ok())
        .filter(|t| *t <= now && *t > now - REVIEW_MS);
    observed.ok_or_else(|| invalid("expired or invalid file review"))
}

fn drain_stamp(source: &Path) -> io::Result<Option<(u64, u64, i64, i64)>> {
    match fs::symlink_metadata(source.join(".drain")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(m) if m.is_file() && m.nlink() == 1 => {
            Ok(Some((m.dev(), m.ino(), m.ctime(), m.ctime_nsec())))
        }
        _ => Err(invalid("invalid drain marker")),
    }
}

pub(crate) fn inspect(source: &Path, backup: &Path, expected: Option<&str>) -> io::Result<()> {
    let observed = review_time(expected, millis())?;
    let src = private_dir(source)?;
    let dest = private_dir(backup)?;
    let origin = source.canonicalize()?;
    let archive = backup.canonicalize()?;
    if archive.starts_with(&origin)
        || origin.starts_with(&archive)
        || (src.dev(), src.ino()) == (dest.dev(), dest.ino())
    {
        return Err(invalid("separate preview and archive directories required"));
    }
    let lock = File::open(source)?;
    if expected.is_some() {
        // The server holds this exact directory lock while it can accept work.
        lock.try_lock().map_err(io::Error::from)?;
    }
    let stamp = drain_stamp(source)?;
    let mut receipts = BTreeSet::new();
    let mut outputs = BTreeSet::new();
    let mut draining = false;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| invalid("unknown spool entry"))?;
        if !entry.file_type()?.is_file() {
            return Err(invalid("unexpected preview entry type"));
        }
        if name == ".handoff" {
            return Err(invalid(
                "use paired transfer verification for a managed spool",
            ));
        }
        if name == ".drain" {
            draining = true;
        } else if let Some(id) = name.strip_suffix(".json").filter(|s| lower_hex(s, 32)) {
            receipts.insert(id.to_owned());
        } else if let Some(id) = name.strip_suffix(".html").filter(|s| lower_hex(s, 32)) {
            outputs.insert(id.to_owned());
        } else {
            return Err(invalid("unknown or pending preview entry"));
        }
        if receipts.len() > MAX_JOBS || outputs.len() > MAX_JOBS {
            return Err(invalid("preview capacity exceeded"));
        }
    }
    if receipts.is_empty() || !outputs.is_subset(&receipts) {
        return Err(invalid("missing receipt history"));
    }
    let mut tasks = Vec::new();
    let mut blockers = 0;
    for id in receipts {
        let raw = regular(&source.join(format!("{id}.json")), 8192)?;
        let r: Receipt = serde_json::from_slice(&raw)?;
        if r.project != PROJECT
            || r.task_id != id
            || !lower_hex(&r.revision, 64)
            || !lower_hex(&r.accepted_request_id, 32)
            || r.version == 0
            || r.accepted_ms <= 0
            || r.source.is_empty()
            || r.agent.is_empty()
        {
            return Err(invalid("unrecognized receipt"));
        }
        let status = if r.state == "expired" {
            if outputs.contains(&id)
                || r.sha256.is_some()
                || r.size.is_some()
                || !matches!((r.deadline_ms,r.finished_ms),(Some(end),Some(done)) if r.accepted_ms < end && end <= done)
            {
                return Err(invalid("inconsistent expired receipt"));
            }
            // Preserve the negative receipt for handoff, even when no HTML was produced.
            let archived = regular(&backup.join(format!("{id}.json")), 8192)
                .and_then(|raw| serde_json::from_slice::<Receipt>(&raw).map_err(io::Error::from));
            if archived.is_ok_and(|copy| copy == r)
                && !backup.join(format!("{id}.html")).try_exists()?
            {
                "expired_receipt_preserved"
            } else {
                "expired_receipt_missing"
            }
        } else if r.state != "done" || !r.finished_ms.is_some_and(|t| t >= r.accepted_ms) {
            "unresolved"
        } else {
            let data = regular(&source.join(format!("{id}.html")), MAX_BYTES)?;
            if r.size != Some(data.len()) || r.sha256 != Some(hex_digest(&data)) {
                return Err(invalid("source output integrity check failed"));
            }
            if matching_copy(&r, backup).is_ok() {
                "copied"
            } else {
                "missing_or_invalid_copy"
            }
        };
        if !matches!(status, "copied" | "expired_receipt_preserved") {
            blockers += 1
        }
        tasks.push(json!({"task_id":id,"status":status,"receipt_sha256":hex_digest(&raw)}));
    }
    if stamp != drain_stamp(source)? || draining != stamp.is_some() {
        return Err(invalid("drain changed during file review"));
    }
    let digest = hex_digest(&serde_json::to_vec(&json!({
        "spool":[src.dev(),src.ino()],"archive":[dest.dev(),dest.ino()],"drain":stamp,"tasks":tasks,"observed":observed
    }))?);
    let version = format!("{observed:016x}.{digest}");
    if !(observed..observed + REVIEW_MS).contains(&millis()) {
        return Err(invalid("file review timed out"));
    }
    let unchanged = expected.is_none_or(|v| v == version);
    let ok = draining && blockers == 0 && unchanged;
    println!(
        "{}",
        json!({"scope":"preview_files_only","draining":draining,"tasks":tasks,
        "blocked_tasks":blockers,"version":version,"unchanged":unchanged,
        "observed_at_ms":observed,"valid_until_ms":observed+REVIEW_MS,
        "same_filesystem":src.dev()==dest.dev(),"verified":expected.is_some() && ok})
    );
    if expected.is_some() && !ok {
        return Err(invalid("preview files not ready or report changed"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_does_not_survive_expiry_or_clock_reversal() {
        let tag = format!("{:016x}.{}", 100000, "a".repeat(64));
        assert_eq!(review_time(Some(&tag), 129999).unwrap(), 100000);
        for now in [99999, 130000, 200000] {
            assert!(review_time(Some(&tag), now).is_err());
        }
        assert!(review_time(Some("legacy"), 100000).is_err());
    }
}
