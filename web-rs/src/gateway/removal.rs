//! Expiring, owner-bound read-only impact reviews. The receipt identifies a
//! calculation only. There is no command to drain a host or revoke membership.
use super::{network::Network, owner, sha};
use crate::mesh::{exit::*, *};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap as Map, VecDeque},
    os::unix::fs::PermissionsExt,
};
struct Review {
    id: String,
    user: String,
    device: String,
    evidence: String,
    observed: i64,
    until: i64,
}
#[derive(Default)]
pub(super) struct Reviews(VecDeque<Review>);
fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn ms(v: &Value) -> i64 {
    v.as_i64().unwrap_or_default()
}
fn reason(why: &str, id: &str) -> Value {
    json!({"reason":why,"node":id})
}
fn next(rows: &[Value]) -> &'static str {
    for (k, v) in [
        ("unsettled_result", "reconcile_results"),
        ("in_flight", "wait_for_receipts"),
        ("project_copy_unverified", "verify_project_copy"),
        ("no_independent_copy", "verify_replica"),
        ("capacity_exhausted", "verify_capacity"),
        ("no_approved_provider", "verify_provider"),
        ("publisher_on_member", "handoff_publisher"),
        ("sole_admission_publisher", "verify_publisher"),
        ("no_independent_publisher", "verify_publisher"),
        ("no_alternate_link", "verify_alternate"),
        ("replace_contact", "verify_alternate"),
        ("active_peer_grant", "review_grants"),
    ] {
        if rows.iter().any(|r| r["reason"] == k) {
            return v;
        }
    }
    "refresh_evidence"
}
impl Network {
    fn catalog(&self) -> Option<Catalog> {
        let meta = self.exit_dir.symlink_metadata().ok()?;
        if !meta.is_dir() || meta.permissions().mode() & 0o022 != 0 {
            return None;
        }
        let c: Catalog = file(&self.exit_dir.join("catalog.json"), 8192, false).ok()?;
        c.valid(&self.topology).then_some(c)
    }
    pub fn review(
        &mut self,
        id: &str,
        user: &str,
        prior: Option<&str>,
        t: i64,
    ) -> Result<Value, u16> {
        let snapshot = self.view(t);
        let d = &self.topology.config;
        if id == d.controller
            || !d
                .hosts
                .get(id)
                .is_some_and(|h| matches!(h.kind.as_str(), "member" | "relay"))
        {
            return Err(400);
        }
        let member = d.hosts[id].kind == "member";
        let alt = d
            .contacts
            .iter()
            .position(|n| n == id)
            .map(|i| &d.contacts[1 - i]);
        let mut until = t + 30000;
        let mut blockers = vec![];
        let mut unknown = vec![];
        let mut body = json!({"node":id,"asOfMs":t,"revision":self.current().policy.revision,"canRemove":false,"rechecked":prior.is_some()});
        let mut evidence = vec![json!(id)];
        for key in [
            "policy",
            "paths",
            "nodes",
            "sharedEgress",
            "standbyAdmission",
            "publisherDevices",
        ] {
            evidence.push(snapshot[key].clone())
        }
        if let Some(alt) = alt {
            body["alternative"] = json!(alt);
            blockers.push(reason("replace_contact", id));
            unknown.push(reason("cold_start_after_exit", alt));
            if !self.topology.binding.is_empty() {
                let a = &d.hosts[id].domain;
                let b = &d.hosts[alt].domain;
                if a.is_empty() || b.is_empty() {
                    unknown.push(reason("contact_domain_unconfirmed", alt))
                } else if a == b {
                    blockers.push(reason("shared_contact_domain", alt))
                }
            }
        }
        let publishers = list(&snapshot["admissionPublishers"]);
        if publishers.len() == 1 && publishers[0] == id {
            blockers.push(reason("sole_admission_publisher", id))
        }
        let mut independent = false;
        for row in list(&snapshot["publisherDevices"]["devices"]) {
            let device = s(&row["id"]);
            if row["state"] == "running"
                && row["host"] != id
                && row["host"] != d.controller
                && id != d.publisher_relay
            {
                independent = true
            }
            if row["host"] == id
                && (row["mode"] == "enabled"
                    || matches!(s(&row["mode"]), "retired" | "paused") && row["state"] != "stopped")
            {
                blockers.push(reason("publisher_on_member", device))
            }
            if id == d.publisher_relay && row["mode"] == "enabled" {
                unknown.push(reason("publisher_relay_dependency", device))
            }
            let at = ms(&row["observedAtMs"]);
            if at > 0 && row["state"] != "stale" {
                until = until.min(at + 45000)
            }
            let expires = ms(&row["expiresAtMs"]);
            if expires > t {
                until = until.min(expires)
            }
        }
        if id == d.admission_source && publishers.len() > 1 && !independent {
            unknown.push(reason("admission_without_management_host", &d.controller));
            blockers.push(reason("no_independent_publisher", id))
        }
        if self.topology.binding.is_empty() && matches!(id, "B" | "C") {
            let v = &snapshot["readDelivery"];
            if !v.is_null() {
                body["readDelivery"] = v.clone();
                evidence.push(v.clone());
                let observed = ms(&v["observedAtMs"]);
                if observed > 0 {
                    until = until.min(observed + 40000)
                }
            }
            match s(&v["state"]) {
                "" | "unknown" => unknown.push(reason("read_delivery_unknown", id)),
                "confirmed" => {
                    blockers.push(reason("active_peer_grant", id));
                    until = until.min(ms(&v["validUntilMs"]))
                }
                "withdrawn" => {}
                _ => unknown.push(reason("read_withdrawal_unconfirmed", id)),
            }
        }
        let a = &snapshot["standbyAdmission"];
        if a["state"] == "running" {
            until = until
                .min(ms(&a["observedAtMs"]) + 40000)
                .min(ms(&a["expiresAtMs"]))
        }
        for row in list(&snapshot["nodes"]) {
            let node = s(&row["node"]);
            let at = ms(&row["observedAtMs"]);
            if at > 0 && row["state"] != "stale" {
                until = until.min(at + 75000)
            }
            if !matches!(s(&row["state"]), "applied" | "degraded") {
                unknown.push(reason("member_confirmation", node));
                continue;
            }
            if let Some(alt) = alt
                && node != id
                && node != alt
            {
                match s(&row["links"][alt]) {
                    "up" => {}
                    "down" | "missing" => blockers.push(reason("no_alternate_link", node)),
                    _ => unknown.push(reason("alternate_link", node)),
                }
            }
        }
        body["affected"] = json!(
            list(&snapshot["paths"])
                .iter()
                .filter(|r| r["from"] == id
                    || r["to"] == id
                    || r["via"] == id
                    || r["via"] == "unknown")
                .collect::<Vec<_>>()
        );
        let shared = list(&snapshot["sharedEgress"]);
        for pair in shared {
            if pair["first"] == id {
                unknown.push(reason("shared_egress", s(&pair["second"])))
            }
            if pair["second"] == id {
                unknown.push(reason("shared_egress", s(&pair["first"])))
            }
        }
        if member {
            if !self.topology.binding.is_empty() {
                unknown.push(reason("read_delivery_unknown", id))
            }
            for why in ["accepted_work", "verified_copies", "replacement_capacity"] {
                unknown.push(reason(why, id))
            }
        }
        unknown.push(reason("withdrawal_receipts", id));
        let mut executors = vec![];
        let mut tasks = vec![];
        let mut resources = vec![];
        if member && let Some(mut cat) = self.catalog() {
            let binding = cat.binding().map_err(|_| 503u16)?;
            body["catalogGeneration"] = json!(cat.generation);
            evidence.push(json!(cat));
            let mut records = Map::new();
            for row in list(&snapshot["nodes"]) {
                let node = s(&row["node"]);
                let proof =
                    file::<Witness>(&self.exit_dir.join(format!("{node}.json")), 8192, false).ok();
                let Some(w) = proof.filter(|w| {
                    row["state"] == "applied"
                        && self
                            .keys
                            .get(node)
                            .is_some_and(|k| w.valid(&self.topology, node, &binding, k, t))
                }) else {
                    unknown.push(reason("inventory_confirmation", node));
                    continue;
                };
                let inv = w.inventory;
                until = until.min(inv.observed_at_ms + 75000);
                evidence.push(json!(inv));
                let mut e = json!({"node":node,"observedAtMs":inv.observed_at_ms,"draining":inv.draining,"freeSlots":inv.free_slots,"accepted":inv.accepted.len(),"unsettled":inv.unsettled.len()});
                if let Some(h) = &inv.handoff {
                    e["stage"] = json!(h.stage);
                    e["change"] = json!(h.change)
                }
                executors.push(e);
                if id == node || inv.draining {
                    for (ids, state, why) in [
                        (&inv.accepted, "accepted", "in_flight"),
                        (&inv.unsettled, "unsettled", "unsettled_result"),
                    ] {
                        for task in ids {
                            tasks.push(json!({"node":node,"task":task,"state":state}))
                        }
                        if !ids.is_empty() {
                            blockers.push(reason(why, node))
                        }
                    }
                }
                records.insert(node.to_owned(), inv);
            }
            for pair in shared {
                let left = cat.domains[s(&pair["first"])].clone();
                let right = cat.domains[s(&pair["second"])].clone();
                for domain in cat.domains.values_mut() {
                    if domain == &right {
                        domain.clone_from(&left)
                    }
                }
            }
            resources = cat.simulate(id, &records);
            for item in &resources {
                let why = s(&item["reason"]);
                let who = s(&item["owner"]);
                match why {
                    "named_endpoint_lost"
                    | "copy_verified"
                    | "replacement_candidate"
                    | "handoff_confirmed" => {}
                    "owner_unconfirmed" | "provider_unconfirmed" => unknown.push(reason(why, who)),
                    _ => blockers.push(reason(why, who)),
                }
            }
        } else if member {
            unknown.push(reason("resource_catalog", id))
        }
        if until <= t {
            return Err(409);
        }
        let digest = hex(&sha(&encode(&evidence).map_err(|_| 503u16)?));
        let review = if let Some(old) = prior {
            let known = self
                .reviews
                .0
                .iter()
                .find(|v| {
                    v.id == old
                        && v.user == user
                        && v.device == id
                        && v.evidence == digest
                        && v.observed <= t
                        && v.until > t
                })
                .ok_or(409u16)?;
            until = until.min(known.until);
            old.into()
        } else {
            let rid = owner::id::<18>().map_err(|_| 503u16)?;
            if self.reviews.0.len() == 64 {
                self.reviews.0.pop_front();
            }
            self.reviews.0.push_back(Review {
                id: rid.clone(),
                user: user.into(),
                device: id.into(),
                evidence: digest.clone(),
                observed: t,
                until,
            });
            rid
        };
        body["reviewId"] = json!(review);
        body["evidenceId"] = json!(digest);
        body["validUntilMs"] = json!(until);
        body["nextAction"] = json!(next(&blockers));
        body["blockers"] = json!(blockers);
        body["unknown"] = json!(unknown);
        body["executors"] = json!(executors);
        body["tasks"] = json!(tasks);
        body["resources"] = json!(resources);
        Ok(body)
    }
}
