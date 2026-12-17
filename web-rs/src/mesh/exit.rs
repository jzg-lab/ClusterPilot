use super::*;
use serde_json::{Value, json};
const INVENTORY: &str = "clusterpilot exit inventory v1\0";
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub generation: u64,
    pub domains: Map<String, String>,
    pub items: Vec<Resource>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub topology: String,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub id: String,
    pub kind: String,
    pub owner: String,
    pub revision: String,
    pub allowed: Vec<String>,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Inventory {
    pub node: String,
    pub catalog: String,
    pub observed_at_ms: i64,
    pub draining: bool,
    pub free_slots: usize,
    pub accepted: Vec<String>,
    pub unsettled: Vec<String>,
    pub verified: Map<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff: Option<Handoff>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Handoff {
    pub from: String,
    pub to: String,
    pub stage: String,
    pub generation: u64,
    pub change: String,
    pub scope: String,
    pub manifest: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Witness {
    pub inventory: Inventory,
    pub signature: String,
}
impl Handoff {
    fn valid(&self, t: &Topology, v: &Inventory) -> bool {
        let idle = v.accepted.is_empty() && v.unsettled.is_empty();
        t.members.contains(&self.from)
            && t.members.contains(&self.to)
            && self.from != self.to
            && (1..=MAX).contains(&self.generation)
            && check_hex(&self.change, 32)
            && check_hex(&self.scope, 64)
            && check_hex(&self.manifest, 64)
            && (self.stage == "active" || v.free_slots == 0 && v.draining)
            && match self.stage.as_str() {
                "draining" => self.from == v.node,
                "retired" => self.from == v.node && idle,
                "reserved" => self.to == v.node && idle,
                "active" => self.to == v.node && !v.draining,
                _ => false,
            }
    }
}
impl Inventory {
    pub fn valid(&self, t: &Topology, now: i64) -> bool {
        let mut ids = Set::new();
        t.members.contains(&self.node)
            && check_hex(&self.catalog, 64)
            && (now - 74999..=now).contains(&self.observed_at_ms)
            && self.free_slots <= 64
            && self.accepted.len() + self.unsettled.len() <= 64
            && self.verified.len() <= 64
            && self.handoff.as_ref().is_none_or(|h| h.valid(t, self))
            && self
                .accepted
                .iter()
                .chain(&self.unsettled)
                .all(|id| label(id) && ids.insert(id))
            && self
                .verified
                .iter()
                .all(|(k, v)| label(k) && check_hex(v, 64))
    }
    pub fn sign(
        self,
        t: &Topology,
        node: &str,
        key: &Ed25519KeyPair,
        now: i64,
    ) -> io::Result<Witness> {
        if self.node != node || !self.valid(t, now) {
            return Err(bad());
        }
        let signature = STANDARD.encode(key.sign(&message(INVENTORY, &self)?));
        Ok(Witness {
            inventory: self,
            signature,
        })
    }
}
impl Witness {
    pub fn valid(&self, t: &Topology, node: &str, binding: &str, key: &str, now: i64) -> bool {
        let v = &self.inventory;
        v.node == node
            && v.catalog == binding
            && v.valid(t, now)
            && message(INVENTORY, v).is_ok_and(|b| verify(key, &self.signature, &b))
    }
}
impl Catalog {
    pub fn valid(&self, t: &Topology) -> bool {
        let mut seen = Set::new();
        self.topology == t.binding
            && (1..=MAX).contains(&self.generation)
            && self.domains.len() == t.members.len()
            && self.items.len() <= 64
            && t.members.iter().all(|n| {
                self.domains.get(n).is_some_and(|v| {
                    label(v)
                        && (t.config.hosts[n].domain.is_empty() || &t.config.hosts[n].domain == v)
                })
            })
            && self.items.iter().all(|r| {
                let mut used = Set::new();
                label(&r.id)
                    && seen.insert(&r.id)
                    && t.members.contains(&r.owner)
                    && match r.kind.as_str() {
                        "named" | "project" => r.allowed.is_empty() && r.revision.is_empty(),
                        "replica" | "service" => check_hex(&r.revision, 64),
                        _ => false,
                    }
                    && r.allowed
                        .iter()
                        .all(|id| t.members.contains(id) && id != &r.owner && used.insert(id))
            })
    }
    pub fn binding(&self) -> io::Result<String> {
        Ok(hex(&sha(&encode(self)?)))
    }
    fn confirmed<'a>(
        &self,
        item: &Resource,
        records: &'a Map<String, Inventory>,
    ) -> Option<&'a String> {
        let src = records.get(&item.owner)?;
        let h = src.handoff.as_ref()?;
        if h.stage != "retired"
            || h.from != item.owner
            || item.id != "preview-build"
            || item.kind != "service"
            || !item.allowed.contains(&h.to)
            || self.domains[&h.from] == self.domains[&h.to]
        {
            return None;
        }
        let dest = records.get(&h.to)?;
        let mut expected = h.clone();
        expected.stage = "active".into();
        (!dest.draining
            && dest.catalog == src.catalog
            && dest.verified.get(&item.id) == Some(&item.revision)
            && dest.handoff.as_ref() == Some(&expected))
        .then_some(&h.to)
    }
    pub fn simulate(&self, remove: &str, records: &Map<String, Inventory>) -> Vec<Value> {
        let retiring = |id: &str| {
            id == remove
                || records.get(id).is_some_and(|v| {
                    v.draining && v.handoff.as_ref().is_none_or(|h| h.stage != "reserved")
                })
        };
        let mut rows = vec![];
        let mut candidates: Map<usize, Vec<String>> = Map::new();
        for r in &self.items {
            if !retiring(&r.owner) {
                continue;
            }
            let i = rows.len();
            let mut row = json!({"id":r.id,"owner":r.owner});
            let reason = if r.kind == "project" {
                "project_copy_unverified"
            } else if r.kind == "named" {
                "named_endpoint_lost"
            } else if let Some(to) = self.confirmed(r, records)
                && !retiring(to)
            {
                row["alternate"] = json!(to);
                "handoff_confirmed"
            } else if records.get(&r.owner).and_then(|v| v.verified.get(&r.id)) != Some(&r.revision)
            {
                "owner_unconfirmed"
            } else {
                let mut why = if r.kind == "replica" {
                    "no_independent_copy"
                } else {
                    "no_approved_provider"
                };
                for id in &r.allowed {
                    if retiring(id) || self.domains[id] == self.domains[&r.owner] {
                        continue;
                    }
                    let Some(standby) = records.get(id) else {
                        why = "provider_unconfirmed";
                        continue;
                    };
                    if standby.verified.get(&r.id) != Some(&r.revision) {
                        continue;
                    }
                    if r.kind == "replica" {
                        row["alternate"] = json!(id);
                        why = "copy_verified";
                        break;
                    }
                    candidates.entry(i).or_default().push(id.clone());
                }
                why
            };
            row["reason"] = json!(reason);
            rows.push(row)
        }
        // Augmenting paths keep a flexible service from taking the sole slot of
        // a service with one approved provider. No reservation is persisted.
        fn assign(
            i: usize,
            c: &Map<usize, Vec<String>>,
            used: &mut Map<String, Vec<usize>>,
            seen: &mut Set<String>,
            records: &Map<String, Inventory>,
        ) -> bool {
            for n in &c[&i] {
                if !seen.insert(n.clone()) {
                    continue;
                }
                let slots = used.entry(n.clone()).or_default();
                if slots.len() < records[n].free_slots {
                    slots.push(i);
                    return true;
                }
                for (j, prior) in slots.clone().into_iter().enumerate() {
                    if assign(prior, c, used, seen, records) {
                        used.get_mut(n).unwrap()[j] = i;
                        return true;
                    }
                }
            }
            false
        }
        let mut used = Map::new();
        for &i in candidates.keys() {
            rows[i]["reason"] = json!("capacity_exhausted");
            assign(i, &candidates, &mut used, &mut Set::new(), records);
        }
        for (provider, indices) in used {
            for i in indices {
                rows[i]["reason"] = json!("replacement_candidate");
                rows[i]["alternate"] = json!(provider)
            }
        }
        rows
    }
}
