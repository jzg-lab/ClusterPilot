//! Trusted service workspace. A row has its own stable ID even when it
//! has never been represented by an object in the cognition graph.
use super::Reading;
use crate::cognition::{Batch, Context, Fault, Id, Kernel, Outcome};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: Id,
    pub object: Option<Id>,
    #[serde(flatten)]
    pub reading: Reading,
    pub current: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub awaiting_source: bool,
    pub editable: bool,
    pub projects: Vec<Id>,
    pub receipt: Option<String>,
    pub skipped: bool,
    #[serde(skip)]
    pub answered: i64,
}

// One private file, independent of the graph's object, edge and pattern indexes.
// A task retains only changed rows. A reordered report does not create history.
pub fn open(path: &std::path::Path, new: bool) -> Outcome<Connection> {
    let db = Connection::open(path)?;
    if new {
        db.execute_batch(include_str!("records.sql"))?;
    } else {
        // A legacy reader still owns the old file. Leave it untouched.
        db.prepare("SELECT device,item,body FROM service_item LIMIT 0")?;
    }
    Ok(db)
}

pub fn load(db: &Connection, device: Id) -> Outcome<(Vec<Item>, Vec<Id>)> {
    let mut stmt=db.prepare_cached(
        "SELECT item, added, answered, body, position FROM service_item WHERE device=? ORDER BY position")?;
    let mut rows = stmt.query([device])?;
    let mut items = vec![];
    let mut added = vec![];
    while let Some(row) = rows.next()? {
        let mut item: Item = serde_json::from_str(&row.get::<_, String>(3)?)?;
        if item.id != row.get::<_, Id>(0)?
            || !item.reading.check()
            || row.get::<_, usize>(4)? != items.len()
            || item.object.is_some_and(|id| id != item.id)
            || item.object.is_none() && !item.projects.is_empty()
            || item.skipped && !item.projects.is_empty()
        {
            return Err(Fault::Conflict);
        }
        item.answered = row.get(2)?;
        if row.get::<_, bool>(1)? {
            if !item.current {
                return Err(Fault::Conflict);
            }
            added.push(item.id);
        }
        items.push(item);
    }
    Ok((items, added))
}

pub struct Update<'a> {
    pub device: Id,
    pub before: &'a [Item],
    pub after: &'a [Item],
    pub added: &'a [Id],
}

impl Update<'_> {
    pub fn commit(&self, k: &mut Kernel, ctx: &Context<'_>, batch: &Batch) -> Outcome<()> {
        let choice = matches!(ctx.subject, "owner" | "assistant");
        if !choice && ctx.subject != "registry" {
            return Err(Fault::Denied);
        }
        k.commit_with(ctx, batch, ctx.subject == "owner", |tx| {
            self.write(tx, ctx.task, choice)
        })?;
        Ok(())
    }

    fn write(&self, db: &Connection, task: &str, choice: bool) -> Outcome<()> {
        let old: std::collections::BTreeMap<_, _> = self
            .before
            .iter()
            .enumerate()
            .map(|(pos, r)| (r.id, (pos, r)))
            .collect();
        let added: BTreeSet<_> = self.added.iter().copied().collect();
        if !choice {
            db.execute(
                "UPDATE service_item SET added=0 WHERE device=? AND added=1",
                [self.device],
            )?;
        }
        let mut current=db.prepare_cached("INSERT INTO service_item(device,item,position,added,answered,body) VALUES(?,?,?,?,?,?)
            ON CONFLICT(device,item) DO UPDATE SET position=excluded.position,added=excluded.added,answered=excluded.answered,body=excluded.body")?;
        let mut delta = db.prepare_cached(
            "INSERT INTO service_delta(task,device,item,change,body) VALUES(?,?,?,?,?)",
        )?;
        for (pos, item) in self.after.iter().enumerate() {
            let change = match old.get(&item.id) {
                Some((prior, r)) if *r == item => {
                    if pos != *prior {
                        db.execute(
                            "UPDATE service_item SET position=? WHERE device=? AND item=?",
                            params![pos, self.device, item.id],
                        )?;
                    }
                    continue;
                }
                _ if choice => "choice",
                None => "new",
                _ if item.awaiting_source => "uncovered",
                Some((_, r)) if (r.current || r.awaiting_source) && !item.current => "absent",
                Some((_, r)) if !r.current && item.current => "returned",
                _ => "updated",
            };
            let body = serde_json::to_string(item)?;
            current.execute(params![
                self.device,
                item.id,
                pos,
                added.contains(&item.id),
                item.answered,
                body
            ])?;
            delta.execute(params![task, self.device, item.id, change, body])?;
        }
        Ok(())
    }
}
