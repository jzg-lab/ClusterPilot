//! Compare one collection round with the last signed decision, even when
//! contacts are missing. Only a trusted collector can attest where each
//! observation came from. No report can certify network-wide revocation.
use super::{Result, Signed, Store, bad, bounded, decode, id};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, io, path::Path};
use time::OffsetDateTime;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    network: String,
    contacts: Vec<String>,
    max_age_seconds: i64,
}

// The authenticated source is assigned by the collector, independently of
// the identity printed by the remote program.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    from: String,
    observation: Observation,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    contact: String,
    network: String,
    stage: String,
    version: u64,
    digest: String,
    active_members: usize,
    observed_unix: i64,
    expires_unix: i64,
    public_keys_verified_by_rpc: bool,
}

fn evaluate(
    latest: &Signed,
    inventory: Inventory,
    samples: Vec<Sample>,
    now: i64,
) -> Result<Value> {
    let policy = &latest.policy;
    policy.check(&inventory.network, now)?;
    if inventory.max_age_seconds <= 0 || inventory.contacts.is_empty() {
        return Err(bad("expected contacts and a positive freshness window"));
    }
    let mut state = BTreeMap::new();
    for name in inventory.contacts {
        if !id(&name) || state.insert(name, json!({"status":"missing"})).is_some() {
            return Err(bad("invalid or repeated contact"));
        }
    }
    let expected = latest.digest()?;
    let count = policy.projection(now).len();
    let mut matched = 0;
    for Sample {
        from,
        observation: r,
    } in samples
    {
        let item = state
            .get_mut(&from)
            .ok_or_else(|| bad("unregistered contact"))?;
        if item["status"] != "missing"
            || from != r.contact
            || r.network != inventory.network
            || r.stage != "runtime_metadata_match"
            || r.public_keys_verified_by_rpc
        {
            return Err(bad("inconsistent contact or observation"));
        }
        let status = if r.observed_unix <= 0 || r.observed_unix > now {
            "clock_error"
        } else if r.expires_unix <= now {
            "expired"
        } else if now - r.observed_unix >= inventory.max_age_seconds {
            "stale"
        } else if r.version < policy.version {
            "behind"
        } else if r.version > policy.version {
            "ahead"
        } else if r.digest != expected
            || r.expires_unix != policy.expires_unix
            || r.observed_unix < policy.issued_unix
            || r.active_members != count
        {
            "mismatch"
        } else {
            matched += 1;
            "match"
        };
        *item = json!({"status":status,"version":r.version,"observed_unix":r.observed_unix});
    }
    Ok(
        json!({"scope":"runtime_metadata_only","network":inventory.network,
        "version":policy.version,"digest":expected,"checked_unix":now,
        "expires_unix":policy.expires_unix,"max_age_seconds":inventory.max_age_seconds,
        "all_metadata_match":matched == state.len(),"revocation_proven":false,
        "matched":matched,"contacts":state}),
    )
}

pub(super) fn run(dir: &Path, inventory: &Path) -> Result<Value> {
    let inventory = decode(inventory)?;
    let samples = serde_json::from_slice(&bounded(io::stdin().lock())?)
        .map_err(|_| bad("unexpected observation list"))?;
    // Read stdin before taking the lock. An unreachable contact must not delay publication.
    let authority = Store::open(dir)?;
    if authority.trust.contact.is_some() {
        return Err(bad("signer store required"));
    }
    let latest = authority
        .latest()?
        .ok_or_else(|| bad("missing publication"))?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    authority.check_clock(now)?;
    evaluate(&latest, inventory, samples, now)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{policy, sign, signer};
    use super::*;

    fn review(names: &[&str], changes: &[(&str, Value)]) -> Result<Value> {
        let inventory = Inventory {
            network: "lab".into(),
            contacts: names.iter().map(|s| s.to_string()).collect(),
            max_age_seconds: 10,
        };
        let mut policy = policy();
        policy.version = 2;
        let latest = sign(policy, &signer());
        let mut samples = Vec::new();
        for (name, change) in changes {
            let mut obs = json!({"stage":"runtime_metadata_match","network":"lab","version":2,
                "contact":name,"digest":latest.digest()?,"observed_unix":109,"expires_unix":120,
                "public_keys_verified_by_rpc":false,"active_members":1});
            obs.as_object_mut()
                .unwrap()
                .extend(change.as_object().unwrap().clone());
            samples.push(Sample {
                from: name.to_string(),
                observation: serde_json::from_value(obs)?,
            });
        }
        evaluate(&latest, inventory, samples, 110)
    }

    #[test]
    fn only_a_complete_fresh_set_can_match() {
        let names = &["B", "D"];
        let b = ("B", json!({}));
        let partial = review(names, std::slice::from_ref(&b)).unwrap();
        assert_eq!(partial["contacts"]["D"]["status"], "missing");
        assert_eq!(partial["all_metadata_match"], false);
        for (value, status) in [
            (json!({"observed_unix":111}), "clock_error"),
            (json!({"observed_unix":100}), "stale"),
            (json!({"expires_unix":110}), "expired"),
            (json!({"version":1}), "behind"),
            (json!({"version":3}), "ahead"),
            (json!({"active_members":2}), "mismatch"),
            (json!({"digest":"changed"}), "mismatch"),
            (json!({}), "match"),
        ] {
            let result = review(names, &[b.clone(), ("D", value)]).unwrap();
            assert_eq!(result["all_metadata_match"], status == "match");
            assert_eq!(result["contacts"]["D"]["status"], status);
            assert_eq!(result["revocation_proven"], false);
        }
    }

    #[test]
    fn ambiguous_or_untrusted_sources_are_rejected() {
        let names = &["B", "D"];
        assert!(review(&[], &[]).is_err());
        assert!(review(&["B", "B"], &[]).is_err());
        assert!(review(names, &[("B", json!({})), ("B", json!({}))]).is_err());
        assert!(review(names, &[("E", json!({}))]).is_err());
        for change in [
            json!({"network":"other"}),
            json!({"contact":"D"}),
            json!({"stage":"rendered"}),
            json!({"public_keys_verified_by_rpc":true}),
            json!({"unknown":true}),
        ] {
            assert!(review(names, &[("B", change)]).is_err());
        }
    }
}
