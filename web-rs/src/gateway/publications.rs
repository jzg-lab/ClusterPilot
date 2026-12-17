use super::{atomic, read, sha};
use crate::mesh::{admission::*, *};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap as Map,
    io,
    path::{Path, PathBuf},
};
const WEEK: i64 = 604800000;
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Status {
    pub state: String,
    pub observed_at_ms: i64,
    pub expires_at_ms: i64,
    pub generation: u64,
}
pub fn status(path: &Path, t: i64) -> Option<Status> {
    let unknown = Some(Status {
        state: "unknown".into(),
        ..Status::default()
    });
    let raw = match read(path, 512, 0o022) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        _ => return unknown,
    };
    let Ok(a) = serde_json::from_slice::<Status>(&raw) else {
        return unknown;
    };
    if !(t - 39999..=t + 1000).contains(&a.observed_at_ms)
        || a.generation == 0
        || match a.state.as_str() {
            "running" => a.expires_at_ms <= t || a.expires_at_ms > t + WEEK,
            "expired" | "blocked" | "pending" | "unreachable" => false,
            _ => true,
        }
    {
        return unknown;
    }
    Some(a)
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipient {
    pub node: String,
    pub confirmed: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Delivery {
    pub observed_at_ms: i64,
    pub version: u64,
    pub recipients: [Recipient; 2],
    pub route_listed: bool,
    pub device_until_ms: i64,
    pub withdraw: bool,
    pub window_confirmed: bool,
    pub window_until_ms: i64,
}
pub fn delivery(path: &Path, t: i64) -> Value {
    let unknown = json!({"state":"unknown","observedAtMs":0,"version":0,"recipients":null,"routeListed":false,"deviceUntilMs":0,"withdraw":false,"windowConfirmed":false,"windowUntilMs":0});
    let Ok(v) = file::<Delivery>(path, 1024, false) else {
        return unknown;
    };
    if !(t - 39999..=t + 1000).contains(&v.observed_at_ms)
        || !(1..=MAX).contains(&v.version)
        || v.recipients[0].node != "B"
        || v.recipients[1].node != "C"
        || !(1..=v.observed_at_ms + WEEK).contains(&v.device_until_ms)
        || !(0..=v.observed_at_ms + WEEK).contains(&v.window_until_ms)
        || (v.window_until_ms > 0) != (v.window_confirmed && !v.withdraw)
    {
        return unknown;
    }
    let mut out = json!(v);
    let state = if !v.window_confirmed || v.recipients.iter().any(|r| !r.confirmed) {
        "pending"
    } else if !v.route_listed && v.withdraw {
        "withdrawn"
    } else if v.device_until_ms <= t || !v.withdraw && v.window_until_ms <= t {
        "expired"
    } else if v.route_listed && !v.withdraw {
        out["validUntilMs"] = json!(v.device_until_ms.min(v.window_until_ms));
        "confirmed"
    } else {
        "pending"
    };
    out["state"] = json!(state);
    out
}
pub struct Publishers {
    file: PathBuf,
    feed: PathBuf,
    registry: Registry,
    reports: Map<String, PublicationReport>,
}
impl Publishers {
    pub fn open(file: PathBuf, feed: PathBuf) -> io::Result<Self> {
        Ok(Self {
            registry: Registry::load(&file)?,
            file,
            feed,
            reports: Map::new(),
        })
    }
    pub fn change(&mut self, version: u64, actor: &str, t: i64, edit: Edit) -> Result<(), u16> {
        let mut next = self.registry.clone();
        if version != next.revision
            || version >= MAX
            || next.changes.last().is_some_and(|c| c.at_ms > t)
        {
            return Err(409);
        }
        let row = match edit {
            Edit::Enroll { name, host, code } => {
                let k = keys(&code).map_err(|_| 400u16)?;
                if !valid_name(&name) || !matches!(host.as_str(), "Mac" | "personal") {
                    return Err(400);
                }
                next.entries.push(Device {
                    id: k.id,
                    name,
                    host,
                    code,
                    mode: "registered".into(),
                    revision: 0,
                    changed_at_ms: 0,
                });
                next.entries.last_mut().unwrap()
            }
            Edit::Decide { id, action } => {
                let d = next
                    .entries
                    .iter_mut()
                    .find(|d| d.id == id && d.mode != "retired")
                    .ok_or(409u16)?;
                d.mode = match action.as_str() {
                    "enable" => "enabled",
                    "pause" => "paused",
                    "retire" => "retired",
                    _ => return Err(400),
                }
                .into();
                d
            }
        };
        next.revision += 1;
        row.revision = next.revision;
        row.changed_at_ms = t;
        next.changes.push(Decision {
            id: row.id.clone(),
            at_ms: t,
            revision: row.revision,
            mode: row.mode.clone(),
            browser_id: actor.into(),
        });
        if next.changes.len() > 64 {
            next.changes.remove(0);
        }
        next.check().map_err(|_| 409u16)?;
        let raw = encode(&next).map_err(|_| 503u16)?;
        if raw.len() > 32768 || Registry::load(&self.file).ok().as_ref() != Some(&self.registry) {
            return Err(503);
        }
        atomic(&self.file, &raw).map_err(|_| 503u16)?;
        self.registry = next;
        Ok(())
    }
    fn feed(&self, a: Option<&Status>) -> Option<Vec<u8>> {
        let a = a?;
        if matches!(a.state.as_str(), "unknown" | "expired" | "blocked")
            || a.expires_at_ms <= a.observed_at_ms
            || a.expires_at_ms - a.observed_at_ms > WEEK
        {
            return None;
        }
        let raw = read(&self.feed, 6000, 0o027).ok()?;
        let p = Publication::parse(&raw).ok()?.policy;
        (p.version == a.generation
            && p.expires_unix == a.expires_at_ms / 1000
            && p.issued_unix <= a.observed_at_ms / 1000)
            .then_some(raw)
    }
    pub fn exchange(
        &mut self,
        p: Packet<PublicationReport>,
        boot: &str,
        t: i64,
        a: Option<&Status>,
    ) -> io::Result<Vec<u8>> {
        let r = &p.report;
        let d = self
            .registry
            .entries
            .iter()
            .find(|d| d.id == r.id)
            .ok_or_else(bad)?;
        if r.revision > d.revision
            || self.reports.get(&r.id).is_some_and(|v| v.at_ms >= r.at_ms)
            || !r.valid(boot, t)
            || !p.verifies(PUBLISHER, &STANDARD.encode(keys(&d.code)?.report))
        {
            return Err(bad());
        }
        let mut reply = Reply {
            id: r.id.clone(),
            revision: d.revision,
            action: d.mode.clone(),
            publication: String::new(),
        };
        if d.mode == "enabled" {
            if a.is_some_and(|a| {
                matches!(a.state.as_str(), "blocked" | "expired")
                    || a.expires_at_ms > 0 && a.expires_at_ms <= t
            }) {
                reply.action = "blocked".into()
            } else if let Some(raw) = self.feed(a) {
                reply.publication = STANDARD.encode(raw)
            } else {
                reply.action = "unavailable".into()
            }
        }
        self.reports.insert(r.id.clone(), p.report);
        encode(&reply)
    }
    pub fn view(&self, t: i64, a: Option<&Status>) -> Value {
        let hash = self.feed(a).map(|raw| hex(&sha(&raw)));
        let mut rows = vec![];
        for d in &self.registry.entries {
            let mut row = json!({"id":d.id,"name":d.name,"host":d.host,"mode":d.mode,"revision":d.revision,"changedAtMs":d.changed_at_ms,"state":"pending"});
            if let Some(r) = self.reports.get(&d.id) {
                row["observedAtMs"] = json!(r.at_ms);
                if r.generation != 0 {
                    row["generation"] = json!(r.generation)
                }
                let state = if r.at_ms <= t - 45000 || r.at_ms > t + 5000 {
                    "stale"
                } else if r.revision != d.revision {
                    "pending"
                } else if d.mode != "enabled" {
                    if r.state == "stopped" {
                        "stopped"
                    } else {
                        "pending"
                    }
                } else if a.is_some_and(|a| matches!(a.state.as_str(), "expired" | "blocked")) {
                    "blocked"
                } else if r.state == "running" {
                    if let Some(a) = a
                        && a.expires_at_ms > t
                        && r.generation == a.generation
                        && hash.as_ref() == Some(&r.digest)
                    {
                        row["expiresAtMs"] = json!(a.expires_at_ms);
                        "running"
                    } else {
                        "unconfirmed"
                    }
                } else if matches!(r.state.as_str(), "disconnected" | "fault") {
                    &r.state
                } else {
                    "pending"
                };
                row["state"] = json!(state);
            }
            rows.push(row)
        }
        json!({"revision":self.registry.revision,"devices":rows})
    }
}
pub enum Edit {
    Enroll {
        name: String,
        host: String,
        code: String,
    },
    Decide {
        id: String,
        action: String,
    },
}
