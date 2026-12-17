//! Recoverable JSONL. Project history is indexed by actor, copy and device
//! generation. A denial erases the projection but leaves the audit intact.
use super::*;
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Write},
    os::unix::fs::OpenOptionsExt,
};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Key {
    pub policy_version: u64,
    pub source: String,
    pub agent: String,
    pub node: String,
    pub action: String,
    pub project: String,
    pub binding: String,
}
impl Key {
    fn from_event(e: &Value) -> Self {
        Self {
            policy_version: e["source_policy_version"].as_u64().unwrap_or_default(),
            source: e["source"].as_str().unwrap_or("A").into(),
            agent: text(&e["agent"]).into(),
            node: text(&e["node"]).into(),
            action: e["action"].as_str().unwrap_or("hostname").into(),
            project: text(&e["project"]).into(),
            binding: text(&e["binding"]).into(),
        }
    }
}
#[derive(Default)]
pub(super) struct History {
    pub rows: Vec<Value>,
    pub success: Option<Value>,
}
#[derive(Default)]
pub(super) struct Index {
    pub policy_floor: u64,
    pub latest: BTreeMap<Key, Value>,
    pub last: BTreeMap<Key, Value>,
    pub projects: BTreeMap<Key, History>,
    pub windows: BTreeMap<String, Value>,
}
pub(super) struct Journal {
    file: File,
    pub index: Index,
    failed: bool,
}
impl Journal {
    pub fn open(path: &Path) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .open(path)?;
        file.try_lock()?;
        let mut index = Index::default();
        let mut reader = BufReader::new(&file);
        let mut len = 0;
        loop {
            let mut line = Vec::new();
            if reader.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            if !line.ends_with(b"\n") {
                file.set_len(len)?;
                file.sync_all()?;
                break;
            }
            len += line.len() as u64;
            let e: Value = serde_json::from_slice(&line)?;
            if !e.is_object() || e.get("at").is_some_and(|t| date(t).is_none()) {
                return Err(bad("invalid journal entry"));
            }
            index.remember(e);
        }
        Ok(Self {
            file,
            index,
            failed: false,
        })
    }
    pub fn record(&mut self, e: &mut Value) -> Result<()> {
        if self.failed {
            return Err(bad("journal failed"));
        }
        let key = Key::from_event(e);
        let r = text(&e["result"]);
        if !key.agent.is_empty()
            && (matches!(r, "unreachable" | "request_expired")
                || (key.action == "project_revision"
                    && !matches!(r, "forbidden" | "service_identity_error" | "ok")))
            && let Some(last) = self.index.last.get(&key)
        {
            e["last_success_at"] = last.clone()
        }
        e["at"] = json!(stamp());
        let mut raw = serde_json::to_vec(e)?;
        raw.push(b'\n');
        let len = self.file.metadata()?.len();
        if let Err(err) = self.file.write_all(&raw).and_then(|_| self.file.sync_all()) {
            self.failed = self
                .file
                .set_len(len)
                .and_then(|_| self.file.sync_all())
                .is_err();
            return Err(err);
        }
        self.index.remember(e.clone());
        Ok(())
    }
}
impl Index {
    fn remember(&mut self, e: Value) {
        let key = Key::from_event(&e);
        self.policy_floor = self.policy_floor.max(key.policy_version);
        if key.action == "read_window" {
            if let Some(w) = e.get("read_window") {
                self.windows.insert(w["scope"].to_string(), w.clone());
            }
            return;
        }
        if !valid_id(&key.node) || !valid_id(&key.agent) {
            return;
        }
        let r = text(&e["result"]);
        if key.action == "project_revision" {
            if !valid_id(&key.project)
                || unhex::<16>(text(&e["request_id"])).is_err()
                || date(&e["at"]).is_none()
            {
                return;
            }
            match r {
                "forbidden" | "service_identity_error" => {
                    self.last.remove(&key);
                    self.projects.remove(&key);
                    return;
                }
                "ok" if valid_revision(&e["revision"]) && date(&e["sampled_at"]).is_some() => {}
                "project_changing"
                | "project_unavailable"
                | "project_access_denied"
                | "project_unsupported"
                | "unreachable"
                | "node_error"
                | "request_expired"
                | "node_identity_error"
                | "clock_uncertain" => {}
                _ => return,
            }
            let h = self.projects.entry(key.clone()).or_default();
            let mut row = pick(&e, &["request_id", "at", "result"]);
            if r == "ok" {
                let rev = &e["revision"];
                row["revision"] = pick(rev, &["branch", "commit"]);
                row["sampled_at"] = e["sampled_at"].clone();
                if let Some(last) = &h.success {
                    if date(&e["sampled_at"]) <= date(&last["sampled_at"]) {
                        row["change"] = json!("out_of_order")
                    } else {
                        row["previous_request_id"] = last["request_id"].clone();
                        row["change"] = json!(match (
                            last["revision"]["branch"] != rev["branch"],
                            last["revision"]["commit"] != rev["commit"]
                        ) {
                            (true, true) => "both_changed",
                            (true, false) => "branch_changed",
                            (false, true) => "commit_changed",
                            _ => "unchanged",
                        })
                    }
                } else {
                    row["change"] = json!("first")
                }
                if row["change"] != "out_of_order" {
                    h.success = Some(row.clone());
                    self.last.insert(key, e["sampled_at"].clone());
                }
            }
            h.rows.push(row);
            if h.rows.len() > 12 {
                h.rows.remove(0);
            }
            return;
        }
        let owner = Key {
            agent: String::new(),
            ..key.clone()
        };
        if matches!(
            r,
            "ok" | "unreachable"
                | "request_expired"
                | "node_identity_error"
                | "service_identity_error"
                | "node_error"
        ) {
            self.latest.insert(owner.clone(), e.clone());
        }
        if key.action == "resources" {
            self.latest.insert(key.clone(), e.clone());
        }
        if r == "ok" {
            for k in [key, owner] {
                if date(&e["sampled_at"]) > self.last.get(&k).and_then(date) {
                    self.last.insert(k, e["sampled_at"].clone());
                }
            }
        }
    }
}
