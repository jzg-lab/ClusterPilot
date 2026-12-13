//! Renewal can extend only the signed publication, never the member grant.
//! The local administrator supplies a fresh public projection obtained by
//! comparing the source file with the live authority on the approved host.
use super::{Member, Policy, Result, Signed, Store, bad, bounded, read};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::signature::Ed25519KeyPair;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, io, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    observed_unix: i64,
    members: Vec<Member>,
}

fn narrow(previous: &Policy, snapshot: Snapshot, now: i64) -> Result<Policy> {
    let at = snapshot.observed_unix;
    if now <= 0
        || at <= 0
        || at > now
        || now.saturating_sub(at) > 60
        || at <= previous.issued_unix
        || previous.expires_unix <= now
    {
        return Err(bad("fresh approval required"));
    }
    let known: BTreeMap<_, _> = previous.members.iter().map(|m| (&m.id, m)).collect();
    for m in &snapshot.members {
        let old = known
            .get(&m.id)
            .ok_or_else(|| bad("cannot add a member during renewal"))?;
        if m.pubkey != old.pubkey
            || m.created_at_unix != old.created_at_unix
            || m.expiry_unix > old.expiry_unix
            || m.expiry_unix <= now
        {
            return Err(bad("member identity or lifetime changed"));
        }
    }
    let p = Policy {
        network: previous.network.clone(),
        version: previous
            .version
            .checked_add(1)
            .ok_or_else(|| bad("version exhausted"))?,
        issued_unix: at,
        expires_unix: at
            .checked_add(7 * 86400)
            .ok_or_else(|| bad("invalid clock"))?,
        members: snapshot.members,
    };
    p.check(&previous.network, now)?;
    Ok(p)
}

pub(super) fn renew(dir: &Path, expected: &str, now: i64) -> Result<Value> {
    let s = Store::open(dir)?;
    if s.trust.contact.is_some() {
        return Err(bad("requires original signer"));
    }
    let previous = s.latest()?.ok_or_else(|| bad("missing approval"))?;
    if previous.digest()? != expected {
        return Err(bad("approval changed, inspect latest"));
    }
    let snapshot: Snapshot = serde_json::from_slice(&bounded(io::stdin().lock())?)
        .map_err(|_| bad("invalid public snapshot"))?;
    let policy = narrow(&previous.policy, snapshot, now)?;
    let pair = Ed25519KeyPair::from_pkcs8(&read(&s.dir.join("signer.pk8"))?)
        .map_err(|_| bad("invalid signing key"))?;
    let signature = STANDARD.encode(pair.sign(&policy.message()?));
    let record = Signed { policy, signature };
    s.accept(&record, now, false)?;
    record.receipt(&s.trust, "renewed")
}

// Guard a live process without rewriting members.json or accepting an older
// signed version. The caller must terminate its child on ANY failed check.
pub(super) fn guard(dir: &Path, expected: &str, now: i64) -> Result<Value> {
    let store = Store::open(dir)?;
    let current = store.latest()?.ok_or_else(|| bad("missing approval"))?;
    if current.digest()? != expected {
        return Err(bad("restart publisher with latest decision"));
    }
    let state = store.render(now, true)?;
    let next = current
        .policy
        .members
        .iter()
        .map(|m| m.expiry_unix)
        .filter(|t| *t > now)
        .min()
        .ok_or_else(|| bad("no active member"))?
        .min(current.policy.expires_unix);
    Ok(json!({"stage":"guarded","version":current.policy.version,
        "active_members":state["active_members"],"stop_unix":next}))
}

#[cfg(test)]
mod tests {
    use super::super::tests::policy;
    use super::*;
    #[test]
    fn only_existing_approved_keys() {
        let mut p = policy();
        let snapshot = |p: &Policy| Snapshot {
            observed_unix: 101,
            members: p.members.clone(),
        };
        let next = narrow(&p, snapshot(&p), 102).unwrap();
        assert_eq!(next.expires_unix, 101 + 7 * 86400);
        assert_eq!(next.projection(109)["C"]["expiry_unix"], 180);
        assert!(narrow(&p, snapshot(&p), 120).is_err());
        assert!(narrow(&p, snapshot(&p), 100).is_err());
        p.expires_unix = 170;
        assert!(narrow(&p, snapshot(&p), 162).is_err());
        for mutate in 0..5 {
            let mut bad = snapshot(&p);
            match mutate {
                0 => bad.members[0].id = "other".into(),
                1 => bad.members[0].pubkey = STANDARD.encode([4; 32]),
                2 => bad.members[0].expiry_unix += 1,
                3 => bad.members[0].created_at_unix -= 1,
                _ => bad.members.push(p.members[0].clone()),
            }
            assert!(narrow(&p, bad, 101).is_err());
        }
        let removed = narrow(
            &p,
            Snapshot {
                observed_unix: 101,
                members: vec![],
            },
            101,
        )
        .unwrap();
        assert!(removed.members.is_empty());
        assert!(
            narrow(
                &removed,
                Snapshot {
                    observed_unix: 102,
                    members: p.members.clone()
                },
                102
            )
            .is_err()
        );
        let mut reduced = snapshot(&p);
        reduced.members[0].expiry_unix = 162;
        assert!(narrow(&p, reduced, 101).is_ok());
    }
}
