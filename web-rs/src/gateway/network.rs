//! Only a recent owner verification may change policy. Signed reports can
//! update observations and receive current state, never change it.
use super::{
    atomic, owner,
    publications::{self, Edit, Publishers},
    removal::Reviews,
    roster::Ledger,
};
use crate::mesh::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap as Map, BTreeSet},
    io,
    net::IpAddr,
    path::{Path, PathBuf},
};
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Change {
    pub policy: Policy,
    pub changed_at_ms: i64,
    pub browser_id: String,
}
pub(super) struct Network {
    pub topology: Topology,
    pub keys: Map<String, String>,
    pub boot: String,
    file: PathBuf,
    history: Vec<Change>,
    observations: Map<String, Report>,
    egress: Map<String, [u8; 32]>,
    evidence: Option<PathBuf>,
    admission: PathBuf,
    read: PathBuf,
    publisher: Option<Publishers>,
    pub exit_dir: PathBuf,
    pub reviews: Reviews,
}
#[derive(Default)]
pub struct Controls {
    pub network: Option<Network>,
    pub roster: Option<Ledger>,
}
impl Controls {
    pub fn load(config: &Path, state: &Path, runtime: &Path) -> Self {
        let roster = Ledger::open(
            &config.join("roster-pin.json"),
            state.join("roster-state.json"),
            config.join("roster-next.signed"),
        )
        .ok();
        let registry = config.join("links-registry.json");
        let network = if registry.symlink_metadata().is_ok() {
            let mut n = Network::open(
                Topology::pilot(),
                &registry,
                state.join("links-policy.json"),
            )
            .ok();
            if let Some(n) = &mut n {
                n.evidence = Some(runtime.join("clusterpilot-web/admission-proof.json"));
                n.admission = runtime.join("clusterpilot-admission-monitor/status.json");
                n.read = runtime.join("clusterpilot-read-status/status.json");
                n.exit_dir = config.join("exit");
                n.publisher = Publishers::open(
                    state.join("publishers.json"),
                    runtime.join("clusterpilot-publication/approved.signed"),
                )
                .ok();
            } else {
                eprintln!("network settings unavailable, check saved policy and registry")
            }
            n
        } else {
            None
        };
        Self { network, roster }
    }
    pub fn exchange(&mut self, path: &str, raw: &[u8], ip: IpAddr) -> io::Result<Vec<u8>> {
        let t = now();
        if path.starts_with("/links/v1/roster") {
            let l = self.roster.as_mut().ok_or_else(bad)?;
            return match path {
                "/links/v1/roster/challenge" if raw == b"{}" => encode(&l.boot),
                "/links/v1/roster" => l.exchange(decode(raw, 4096)?, t),
                _ => Err(bad()),
            };
        }
        let n = self.network.as_mut().ok_or_else(bad)?;
        match path {
            "/links/v1/challenge" if raw == b"{}" => encode(&n.boot),
            "/links/v1/report" => n.receive(decode(raw, 4096)?, t, ip),
            "/links/v1/publisher" => n.publisher.as_mut().ok_or_else(bad)?.exchange(
                decode(raw, 4096)?,
                &n.boot,
                t,
                publications::status(&n.admission, t).as_ref(),
            ),
            _ => Err(bad()),
        }
    }
    pub fn browser(
        &mut self,
        path: &str,
        raw: &[u8],
        user: &owner::Browser,
        t: time::OffsetDateTime,
    ) -> Result<Value, u16> {
        let id = &user.label.id;
        let fresh = user.fresh(t);
        let t = (t.unix_timestamp_nanos() / 1_000_000) as i64;
        macro_rules! form{
 ($($name:ident:$ty:ty),*)=>{{
 #[derive(Deserialize)]
 #[serde(rename_all="camelCase",deny_unknown_fields)]
 struct Form{$($name:$ty),*}
 serde_json::from_slice::<Form>(raw).map_err(|_|400u16)?
 }}
 }
        let revision = |n: u64| {
            if (1..=MAX).contains(&n) {
                Ok(n)
            } else {
                Err(400u16)
            }
        };
        let write = || if fresh { Ok(()) } else { Err(403u16) };
        if matches!(path, "/api/network/roster" | "/api/network/roster/approve") {
            let ledger = self.roster.as_mut().ok_or(503u16)?;
            if path.ends_with("/approve") {
                let f = form!(revision:u64,digest:String);
                write()?;
                ledger.approve(revision(f.revision)?, &f.digest, id, t)?
            } else {
                form!();
            }
            return Ok(ledger.view());
        }
        let n = self.network.as_mut().ok_or(503u16)?;
        match path {
            "/api/network/status" => {
                form!();
            }
            "/api/network/failover" => {
                let f = form!(revision:u64,primary:String,standby:String);
                write()?;
                n.update(
                    Policy {
                        revision: revision(f.revision)?,
                        primary: f.primary,
                        standby: f.standby,
                        topology: n.topology.binding.clone(),
                    },
                    id,
                    t,
                )?;
            }
            "/api/network/removal-preview" | "/api/network/removal-review" => {
                let (rev, node, prior) = if path.ends_with("review") {
                    let f = form!(revision:u64,node:String,review_id:String);
                    if f.review_id.len() != 24 {
                        return Err(400);
                    }
                    (f.revision, f.node, Some(f.review_id))
                } else {
                    let f = form!(revision:u64,node:String);
                    (f.revision, f.node, None)
                };
                if revision(rev)? != n.current().policy.revision {
                    return Err(409);
                }
                return n.review(&node, id, prior.as_deref(), t);
            }
            "/api/network/publishers"
            | "/api/network/publishers/enroll"
            | "/api/network/publishers/decision" => {
                let p = n.publisher.as_mut().ok_or(503u16)?;
                if path.ends_with("/enroll") {
                    let f = form!(revision:u64,name:String,host:String,code:String);
                    write()?;
                    p.change(
                        revision(f.revision)?,
                        id,
                        t,
                        Edit::Enroll {
                            name: f.name,
                            host: f.host,
                            code: f.code,
                        },
                    )?
                } else if path.ends_with("/decision") {
                    let f = form!(revision:u64,id:String,action:String);
                    write()?;
                    p.change(
                        revision(f.revision)?,
                        id,
                        t,
                        Edit::Decide {
                            id: f.id,
                            action: f.action,
                        },
                    )?
                } else {
                    form!();
                }
                return Ok(p.view(t, publications::status(&n.admission, t).as_ref()));
            }
            _ => return Err(404),
        }
        Ok(n.view(t))
    }
}
impl Network {
    pub fn open(topology: Topology, registry: &Path, path: PathBuf) -> io::Result<Self> {
        let keys: Map<String, String> = file(registry, 8192, false)?;
        let mut seen = BTreeSet::new();
        if keys.is_empty()
            || keys
                .iter()
                .any(|(k, v)| !topology.members.contains(k) || !valid_key(v) || !seen.insert(v))
        {
            return Err(bad());
        }
        let history: Vec<Change> = file(&path, 8192, true)?;
        if history.is_empty() || history.len() > 32 {
            return Err(bad());
        }
        for (i, c) in history.iter().enumerate() {
            if !topology.allows(&c.policy)
                || c.changed_at_ms <= 0
                || if c.policy.revision == 1 {
                    c.policy != topology.initial() || c.browser_id != "setup"
                } else {
                    c.browser_id.len() != 22
                }
            {
                return Err(bad());
            }
            if i > 0 {
                let prev = &history[i - 1];
                if c.policy.revision != prev.policy.revision + 1
                    || c.policy.primary == prev.policy.primary
                    || c.changed_at_ms < prev.changed_at_ms
                {
                    return Err(bad());
                }
            }
        }
        Ok(Self {
            topology,
            keys,
            boot: owner::id::<18>().map_err(|_| bad())?,
            file: path,
            history,
            observations: Map::new(),
            egress: Map::new(),
            evidence: None,
            admission: PathBuf::new(),
            read: PathBuf::new(),
            publisher: None,
            exit_dir: PathBuf::new(),
            reviews: Reviews::default(),
        })
    }
    pub fn current(&self) -> &Change {
        self.history.last().unwrap()
    }
    pub fn receive(&mut self, p: Packet<Report>, t: i64, ip: IpAddr) -> io::Result<Vec<u8>> {
        let id = &p.report.node;
        if !self
            .topology
            .verify(&p, &self.boot, self.keys.get(id).ok_or_else(bad)?, t)
            || self
                .observations
                .get(id)
                .is_some_and(|r| p.report.at_ms <= r.at_ms)
        {
            return Err(bad());
        }
        if self.topology.binding.is_empty()
            && !p.report.admission.is_empty()
            && let Some(path) = &self.evidence
        {
            atomic(path, &encode(&p)?)?
        }
        let addr = ip.to_canonical();
        self.egress.remove(id);
        if !addr.is_loopback()
            && !addr.is_multicast()
            && !addr.is_unspecified()
            && match addr {
                IpAddr::V4(v) => !v.is_link_local() && !v.is_broadcast(),
                IpAddr::V6(v) => !v.is_unicast_link_local(),
            }
        {
            self.egress.insert(
                id.clone(),
                super::sha(format!("{}\0{addr}", self.boot).as_bytes()),
            );
        }
        self.observations.insert(id.clone(), p.report);
        encode(&self.current().policy)
    }
    pub fn update(&mut self, mut p: Policy, actor: &str, t: i64) -> Result<(), u16> {
        let old = self.current();
        if actor.len() != 22 || !self.topology.allows(&p) {
            return Err(400);
        }
        if p.revision + 1 == old.policy.revision && p.primary == old.policy.primary {
            return Ok(());
        }
        if p.revision != old.policy.revision || t < old.changed_at_ms {
            return Err(409);
        }
        if p == old.policy {
            return Ok(());
        }
        let mut votes = 0;
        for r in self.observations.values().filter(|r| r.fresh(t)) {
            if !self.topology.allows(&r.policy)
                || r.policy.revision > old.policy.revision
                || r.policy.revision == old.policy.revision && r.policy != old.policy
            {
                return Err(409);
            }
            votes += usize::from(r.link(&p.primary) == "up")
        }
        if votes < 2 || p.revision >= MAX {
            return Err(409);
        }
        p.revision += 1;
        let mut history = self.history.clone();
        history.push(Change {
            policy: p,
            browser_id: actor.into(),
            changed_at_ms: t,
        });
        if history.len() > 32 {
            history.remove(0);
        }
        if file::<Vec<Change>>(&self.file, 8192, true).ok().as_ref() != Some(&self.history) {
            return Err(503);
        }
        let raw = encode(&history).map_err(|_| 503u16)?;
        if raw.len() > 8192 {
            return Err(503);
        }
        atomic(&self.file, &raw).map_err(|_| 503u16)?;
        self.history = history;
        Ok(())
    }
    fn member(&self, id: &str, t: i64) -> Value {
        let mut row = json!({"node":id,"state":"unknown"});
        let Some(r) = self.observations.get(id) else {
            if !self.keys.contains_key(id) {
                row["state"] = json!("unregistered")
            }
            return row;
        };
        row["observedAtMs"] = json!(r.at_ms);
        if !r.fresh(t) {
            row["state"] = json!("stale");
            return row;
        }
        let p = &self.current().policy;
        row["appliedRevision"] = json!(r.policy.revision);
        row["links"] = json!(r.links);
        let state = if r.policy.revision < p.revision {
            "pending"
        } else if &r.policy != p {
            "conflict"
        } else {
            let mut state = "applied";
            for c in [&p.primary, &p.standby] {
                if c == id {
                    continue;
                }
                if r.link(c) != "up" {
                    state = "degraded"
                } else if row.get("availableContact").is_none() {
                    row["availableContact"] = json!(c)
                }
            }
            state
        };
        row["state"] = json!(state);
        row
    }
    pub fn view(&self, t: i64) -> Value {
        let c = self.current();
        let d = &self.topology.config;
        let mut nodes = vec![];
        let mut paths = vec![];
        let mut shared = vec![];
        let mut publishers = vec![d.admission_source.clone()];
        for (i, id) in self.topology.members.iter().enumerate() {
            nodes.push(self.member(id, t));
            for other in &self.topology.members[i + 1..] {
                let mut via = "unknown";
                if let (Some(a), Some(b)) =
                    (self.observations.get(id), self.observations.get(other))
                    && a.fresh(t)
                    && b.fresh(t)
                {
                    if self.egress.contains_key(id) && self.egress.get(id) == self.egress.get(other)
                    {
                        shared.push(json!({"first":id,"second":other}))
                    }
                    if a.policy == c.policy
                        && b.policy == c.policy
                        && a.at_ms.abs_diff(b.at_ms) <= 30000
                        && a.paths[other] == b.paths[id]
                    {
                        via = &a.paths[other]
                    }
                }
                paths.push(json!({"from":id,"to":other,"via":via}))
            }
        }
        let mut v = json!({"policy":c.policy,"directFirst":true,"contacts":d.contacts,"asOfMs":t,"changedAtMs":c.changed_at_ms,"nodes":nodes,"paths":paths,"sharedEgress":shared});
        if self.topology.binding.is_empty() {
            let a = publications::status(&self.admission, t);
            if let Some(a) = &a {
                if a.state == "running" {
                    publishers.push(d.controller.clone())
                }
                v["standbyAdmission"] = json!(a)
            }
            if let Some(p) = &self.publisher {
                let data = p.view(t, a.as_ref());
                for row in data["devices"].as_array().unwrap() {
                    if row["state"] == "running" {
                        publishers.push(row["id"].as_str().unwrap().into())
                    }
                }
                v["publisherDevices"] = data
            }
            if !self.read.as_os_str().is_empty() {
                v["readDelivery"] = publications::delivery(&self.read, t)
            }
        }
        v["admissionPublishers"] = json!(publishers);
        v
    }
}
