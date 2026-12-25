//! Operator-only copies. No filename or database command comes from the web.
use super::*;
use rusqlite::{Connection, OpenFlags};
use std::{fs, os::unix::fs::OpenOptionsExt};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn source(path: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

// VACUUM INTO includes committed WAL pages. Never copy a running database file.
fn clean(input: &Connection, destination: &Path, remove: &str) -> Result<()> {
    let file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(destination)?;
    input.execute(
        "VACUUM INTO ?1",
        [destination.to_str().ok_or("invalid output path")?],
    )?;
    let copy = Connection::open(destination)?;
    copy.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA secure_delete=ON;")?;
    if !remove.is_empty() {
        copy.execute_batch(remove)?;
        copy.execute_batch("VACUUM;")?;
    }
    if copy.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))? != "ok" {
        return Err("snapshot failed verification".into());
    }
    drop(copy);
    file.sync_all()?;
    Ok(())
}

pub(super) fn inventory(from: &Path, to: &Path) -> Result<()> {
    let db = source(from)?;
    db.prepare("SELECT device, item FROM service_item LIMIT 0")?;
    clean(
        &db,
        to,
        "DROP TABLE IF EXISTS assistant_action; DROP TABLE IF EXISTS assistant_grant;",
    )
}

fn version(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row("PRAGMA data_version", [], |r| r.get(0))
}

pub(super) fn project(dir: &Path, dest: &Path) -> Result<()> {
    if fs::read_to_string(dir.join("pilot.kind"))? != "resource-pilot-v1\n" {
        return Err("unrecognized project".into());
    }
    let graph = source(&dir.join("graph.sqlite"))?;
    let target = source(&dir.join("target.sqlite"))?;
    let before = (version(&graph)?, version(&target)?);
    let actors = target
        .prepare("SELECT actor FROM grants")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    clean(
        &target,
        &dest.join("target.sqlite"),
        "DELETE FROM grants; DELETE FROM checkouts; DROP TABLE IF EXISTS web_grants;",
    )?;
    let path = dest.join("graph.sqlite");
    clean(&graph, &path, "")?;
    if before != (version(&graph)?, version(&target)?) {
        return Err("project changed during snapshot".into());
    }
    // Retain the two logs and receipts, never a usable grant or a host path.
    let mut copy = Kernel::open(&path)?;
    for actor in actors {
        if !actor.starts_with("agent-") {
            return Err("unexpected credential role".into());
        }
        copy.install(&Policy::reader(&actor, 2, 1, 2, []))?;
    }
    drop(copy);
    let db = Connection::open(&path)?;
    db.execute_batch("PRAGMA journal_mode=DELETE;")?;
    fs::File::open(path)?.sync_all()?;
    Ok(())
}
