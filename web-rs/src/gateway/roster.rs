use super::{atomic, owner};
use crate::mesh::{roster::*, *};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap as Map,
    io,
    path::{Path, PathBuf},
};
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Decision {
    previous: Mark,
    mark: Mark,
    node: String,
    at_ms: i64,
    browser_id: String,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct State {
    active: Signed,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    changes: Vec<Decision>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    receipts: Map<String, Packet<Receipt>>,
}
pub struct Ledger {
    pin: Pin,
    state: State,
    path: PathBuf,
    candidate: PathBuf,
    pub boot: String,
    last: Map<String, i64>,
}
impl Ledger {
    pub fn open(pin: &Path, path: PathBuf, candidate: PathBuf) -> io::Result<Self> {
        let pin = file(pin, 65536, false)?;
        let state: State = file(&path, 4 * 65536, true)?;
        if !state.active.valid(&pin)
            || state.active.roster.deployment.generation != 1 + state.changes.len() as u64
        {
            return Err(bad());
        }
        let mut r = state.active.roster.clone();
        let l = Self {
            pin,
            state,
            path,
            candidate,
            boot: owner::id::<18>().map_err(|_| bad())?,
            last: Map::new(),
        };
        for (id, p) in &l.state.receipts {
            if *id != p.report.node || !l.known(id, &p.report.stored) || !r.recognizes(p) {
                return Err(bad());
            }
        }
        let mut next = i64::MAX;
        for d in l.state.changes.iter().rev() {
            if d.mark != r.mark()
                || d.browser_id.len() != 22
                || d.at_ms <= 0
                || d.at_ms > next
                || !r.deployment.hosts.get(&d.node).is_some_and(|h| {
                    h.kind == "member" && h.incarnation == 1 && !h.domain.is_empty()
                })
            {
                return Err(bad());
            }
            next = d.at_ms;
            r.report_keys.remove(&d.node);
            r.deployment.hosts.remove(&d.node);
            r.deployment.generation -= 1;
            if r.mark() != d.previous {
                return Err(bad());
            }
        }
        Topology::new(r.deployment)?;
        Ok(l)
    }
    fn known(&self, id: &str, m: &Mark) -> bool {
        if &self.state.active.roster.mark() == m {
            return true;
        }
        if m.generation == 0 || m.generation > self.state.changes.len() as u64 {
            return false;
        }
        let changes = &self.state.changes[m.generation as usize - 1..];
        &changes[0].previous == m && changes.iter().all(|d| d.node != id)
    }
    fn save(&mut self, state: State) -> io::Result<()> {
        let disk: State = file(&self.path, 4 * 65536, true)?;
        let raw = encode(&state)?;
        if disk != self.state || raw.len() > 4 * 65536 {
            return Err(bad());
        }
        atomic(&self.path, &raw)?;
        self.state = state;
        Ok(())
    }
    fn proposed(&self) -> Result<(Signed, String), &'static str> {
        let s: Signed = file(&self.candidate, 65536, false).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                "none"
            } else {
                "invalid"
            }
        })?;
        let old = &self.state.active.roster;
        if !s.valid(&self.pin) || !s.roster.extend(old) {
            return Err("invalid");
        }
        if s.roster.mark() == old.mark() {
            return Err("approved");
        }
        if s.roster.deployment.generation == old.deployment.generation + 1
            && let Some(id) = s
                .roster
                .report_keys
                .keys()
                .find(|n| !old.deployment.hosts.contains_key(*n))
                .cloned()
        {
            return Ok((s, id));
        }
        Err("invalid")
    }
    fn identity(r: &Roster, id: &str) -> Value {
        let h = &r.deployment.hosts[id];
        let key = STANDARD.decode(&r.report_keys[id]).expect("verified key");
        json!({"node":id,"incarnation":h.incarnation,"domain":h.domain,"reportFingerprint":hex(&super::sha(&key))})
    }
    pub fn view(&self) -> Value {
        let r = &self.state.active.roster;
        let rows = r
            .report_keys
            .keys()
            .map(|id| {
                let mut v = Self::identity(r, id);
                if let Some(p) = self.state.receipts.get(id) {
                    v["savedAtMs"] = json!(p.report.at_ms);
                    v["savedGeneration"] = json!(p.report.stored.generation);
                }
                v
            })
            .collect::<Vec<_>>();
        let mut v =
            json!({"comparisonOnly":true,"network":r.network,"mark":r.mark(),"members":rows});
        match self.proposed() {
            Err(s) => v["proposal"] = json!(s),
            Ok((s, id)) => {
                v["proposal"] = json!("pending");
                v["candidate"] =
                    json!({"mark":s.roster.mark(),"member":Self::identity(&s.roster,&id)})
            }
        }
        v
    }
    pub fn approve(
        &mut self,
        version: u64,
        digest: &str,
        actor: &str,
        now: i64,
    ) -> Result<(), u16> {
        let previous = self.state.active.roster.mark();
        if previous.generation == version + 1 && previous.digest == digest {
            return Ok(());
        }
        let (s, node) = self.proposed().map_err(|_| 409u16)?;
        let mark = s.roster.mark();
        if version != previous.generation
            || digest != mark.digest
            || actor.len() != 22
            || now <= 0
            || self.state.changes.last().is_some_and(|c| c.at_ms > now)
        {
            return Err(409);
        }
        let mut state = self.state.clone();
        state.active = s;
        state.changes.push(Decision {
            previous,
            mark,
            node,
            at_ms: now,
            browser_id: actor.into(),
        });
        self.save(state).map_err(|_| 503)
    }
    pub fn exchange(&mut self, p: Packet<Receipt>, t: i64) -> io::Result<Vec<u8>> {
        let r = &self.state.active.roster;
        let m = &p.report;
        if !r.accepts(&p, &self.boot, t)
            || m.at_ms <= self.last.get(&m.node).copied().unwrap_or_default()
            || m.stored.generation != 0 && !self.known(&m.node, &m.stored)
        {
            return Err(bad());
        }
        if m.stored == r.mark()
            && self
                .state
                .receipts
                .get(&m.node)
                .is_none_or(|v| v.report.stored != m.stored)
        {
            let mut state = self.state.clone();
            state.receipts.insert(m.node.clone(), p.clone());
            self.save(state)?;
        }
        self.last.insert(m.node.clone(), m.at_ms);
        encode(&self.state.active)
    }
}
