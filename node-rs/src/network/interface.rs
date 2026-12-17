//! Authenticated member snapshots. Hints are never trusted as facts. Always
//! re-read the verified local chain (including missed versions) before use.
use super::*;
use std::collections::BTreeMap;
use std::net::Ipv4Addr;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MemberView {
    pub generation: u64,
    pub address: Ipv4Addr,
    pub manager: bool,
    pub publisher: bool,
    pub contact: bool,
    pub until: i64,
    pub identity: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub local: String,
    pub network: String,
    pub version: u64,
    pub digest: String,
    pub expires: i64,
    pub members: BTreeMap<String, MemberView>,
    pub contacts: Vec<String>,
}
impl Snapshot {
    pub fn load(directory: &Path) -> Result<Self> {
        let s = Store::open(directory)?;
        let p = s.participant()?;
        p.live(crate::now())?;
        Self::from_plan(&s, p)
    }

    fn from_plan(s: &Store, p: &Plan) -> Result<Self> {
        let mut members = BTreeMap::new();
        for d in &p.devices {
            let id = &d.id;
            members.insert(
                id.clone(),
                MemberView {
                    generation: d.incarnation,
                    address: d.ipv4,
                    manager: p.managers.contains(id),
                    publisher: p.publishers.contains(id),
                    contact: p.contacts.iter().any(|c| c.id == *id),
                    until: d
                        .credential
                        .as_ref()
                        .map(|m| m.expiry_unix.min(p.expires_unix))
                        .unwrap_or(p.expires_unix),
                    identity: digest(
                        "service-binding",
                        &(&p.network, &s.trust.root, id, d.incarnation, &d.public),
                    )?,
                },
            );
        }
        Ok(Self {
            local: s.local.id.clone(),
            network: p.network.clone(),
            version: p.version,
            digest: p.digest()?,
            expires: p.expires_unix,
            members,
            contacts: p.contacts.iter().map(|c| c.id.clone()).collect(),
        })
    }

    /// Resolve a consumer's checkpoint from the same verified chain under a
    /// single store lock. A hint never supplies the old list or the new one.
    pub fn changes_since(directory: &Path, version: u64, digest: &str) -> Result<Value> {
        let s = Store::open(directory)?;
        let current = s.participant()?;
        let now = crate::now();
        current.live(now)?;
        let snapshot = Self::from_plan(&s, current)?;
        let index = version
            .checked_sub(1)
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(|| bad("invalid membership checkpoint"))?;
        let prior = s
            .chain
            .get(index)
            .ok_or_else(|| bad("membership checkpoint ahead of local history"))?
            .plan();
        if prior.digest()? != digest || !s.local.registered(prior) {
            return Err(bad("unrecognized membership checkpoint, reload members"));
        }
        let before = Self::from_plan(&s, prior)?;
        if before.members[&before.local].identity != snapshot.members[&snapshot.local].identity
            || snapshot.members[&snapshot.local].until <= now
        {
            return Err(bad("local device changed or expired, reload members"));
        }
        let mut result = snapshot.changes(&before)?;
        // A consumer missing one or more transitions must replace its cache
        // even when an intermediate change was undone by the latest decision.
        if result["missed"] == true {
            result["snapshot"] = json!(snapshot);
        }
        Ok(result)
    }
    pub fn changes(&self, prev: &Self) -> Result<Value> {
        if self.network != prev.network
            || self.local != prev.local
            || self.version < prev.version
            || (self.version == prev.version && self != prev)
        {
            return Err(bad("inconsistent member snapshot"));
        }
        let mut changes = Vec::new();
        for id in self
            .members
            .keys()
            .chain(prev.members.keys())
            .collect::<BTreeSet<_>>()
        {
            let kind = match (prev.members.get(id), self.members.get(id)) {
                (None, Some(_)) => "joined",
                (Some(_), None) => "left",
                (Some(a), Some(b)) if a.identity != b.identity => "replaced",
                (Some(a), Some(b)) if a != b => "updated",
                _ => continue,
            };
            changes.push(json!({"device":id,"kind":kind}));
        }
        Ok(
            json!({"version":self.version,"digest":self.digest,"missed":self.version.saturating_sub(prev.version)>1,
         "changes":changes,"contacts_changed":self.contacts!=prev.contacts,"expires_unix":self.expires}),
        )
    }
}

pub async fn path_observation(dir: &Path, to: &str) -> Result<Value> {
    let before = Snapshot::load(dir)?;
    let mut result = json!({"from":before.local,"to":to,"head":{"version":before.version,"digest":before.digest},
        "state":"unknown","service_verified":false});
    let now = crate::now();
    let target = before
        .members
        .get(to)
        .ok_or_else(|| bad("unknown target"))?;
    let until = (now + 10)
        .min(before.expires)
        .min(before.members[&before.local].until)
        .min(target.until);
    if now >= until {
        return Err(bad("expired path participant"));
    }
    match observe::probe(dir, to).await {
        Ok(v)
            if Snapshot::load(dir)? == before
                && v["head"]["digest"] == before.digest
                && (now..until).contains(&crate::now()) =>
        {
            result = v;
            result["state"] = json!(if result["via"] == "direct" {
                "direct"
            } else {
                "relay"
            });
        }
        Err(e)
            if matches!(
                e.to_string().as_str(),
                "peer observations disagree" | "peer observations expired"
            ) =>
        {
            result["reason"] = json!("inconsistent_or_expired")
        }
        _ => result["reason"] = json!("missing_current_proof"),
    }
    result["observed_unix"] = json!(now);
    result["valid_until_unix"] = json!(until);
    Ok(result)
}
