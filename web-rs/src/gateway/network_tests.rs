use super::{
    atomic,
    network::{Change, Controls, Network},
    owner::{Login, Sessions},
    publications::{Edit, Publishers},
    roster::Ledger,
};
use crate::mesh::{admission::*, exit::*, roster::*, *};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::{collections::BTreeMap as Map, path::Path};
use time::OffsetDateTime as Time;
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};
fn key(n: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[n; 32]).unwrap()
}
fn public(n: u8) -> String {
    STANDARD.encode(key(n).public_key())
}
fn network(dir: &Path) -> Network {
    let t = Topology::pilot();
    let registry = dir.join("registry");
    let state = dir.join("policy");
    atomic(
        &registry,
        &encode(&Map::from([("A", public(1)), ("C", public(2))])).unwrap(),
    )
    .unwrap();
    atomic(
        &state,
        &encode(&vec![Change {
            policy: t.initial(),
            changed_at_ms: 100,
            browser_id: "setup".into(),
        }])
        .unwrap(),
    )
    .unwrap();
    Network::open(t, &registry, state).unwrap()
}
fn observation(n: &Network, id: &str, at: i64, via: &str) -> Packet<Report> {
    let r = Report {
        node: id.into(),
        boot: n.boot.clone(),
        at_ms: at,
        policy: n.current().policy.clone(),
        links: Map::from([("B".into(), "up".into()), ("D".into(), "up".into())]),
        paths: n
            .topology
            .members
            .iter()
            .filter(|peer| peer.as_str() != id)
            .map(|peer| {
                (
                    peer.clone(),
                    if matches!(peer.as_str(), "A" | "C") {
                        via
                    } else {
                        "unknown"
                    }
                    .into(),
                )
            })
            .collect(),
        admission: String::new(),
    };
    Packet::sign(r, REPORT, &key(if id == "A" { 1 } else { 2 })).unwrap()
}
#[test]
fn witness_replay_and_order() {
    let d = tempfile::tempdir().unwrap();
    let mut n = network(d.path());
    let t = now();
    let ip = "192.0.2.1".parse().unwrap();
    let first = observation(&n, "A", t, "direct");
    let mut forged = first.clone();
    forged.report.at_ms += 1;
    assert!(n.receive(forged, t, ip).is_err());
    let raw = encode(&first).unwrap();
    assert!(decode::<Packet<Report>>(&raw, 4096).is_ok());
    assert!(decode::<Packet<Report>>(&[b"{ ".as_slice(), &raw[1..]].concat(), 4096).is_err());
    n.receive(first.clone(), t, ip).unwrap();
    assert!(n.receive(first, t, ip).is_err());
    let edit = Policy {
        revision: 1,
        primary: "D".into(),
        standby: "B".into(),
        topology: String::new(),
    };
    let user = "x".repeat(22);
    assert_eq!(n.update(edit.clone(), &user, t), Err(409));
    n.receive(observation(&n, "C", t, "B"), t, ip).unwrap();
    let path = |n: &Network, t| n.view(t)["paths"][1]["via"].clone();
    assert_eq!(path(&n, t), "unknown");
    n.receive(observation(&n, "C", t + 1, "direct"), t + 1, ip)
        .unwrap();
    assert_eq!(path(&n, t + 1), "direct");
    assert_eq!(path(&n, t + 75000), "unknown");
    assert_eq!(n.view(t)["sharedEgress"].as_array().unwrap().len(), 1);
    let v = n.review("B", &user, None, t + 1).unwrap();
    assert_eq!(v["canRemove"], false);
    let rid = v["reviewId"].as_str();
    assert!(n.review("B", "other", rid, t + 2).is_err());
    assert_eq!(n.review("B", &user, rid, t + 2).unwrap()["rechecked"], true);
    assert!(n.review("B", &user, rid, t + 30001).is_err());
    n.update(edit.clone(), &user, t + 2).unwrap();
    n.update(edit, &user, t + 3).unwrap();
    assert!(n.review("B", &user, rid, t + 3).is_err());
    assert_eq!(path(&n, t + 3), "unknown");
    let n = Network::open(
        Topology::pilot(),
        &d.path().join("registry"),
        d.path().join("policy"),
    )
    .unwrap();
    assert_eq!(n.current().policy.revision, 2);
}
#[test]
fn commands_need_exact_fields_and_recent_owner() {
    let dir = tempfile::tempdir().unwrap();
    let t = Time::now_utc();
    let mut sessions =
        Sessions::open(dir.path().join("owner"), "localhost", "https://localhost").unwrap();
    let code = sessions.issue(false, t).unwrap();
    let token = sessions
        .exchange(
            &code,
            "fixture",
            false,
            Login {
                previous: "",
                name: "lab",
                remember: true,
            },
            t,
        )
        .unwrap();
    let mut control = Controls {
        network: Some(network(dir.path())),
        roster: None,
    };
    let u = sessions.lookup(&token, t).unwrap();
    let path = "/api/network/failover";
    for bad in [
        r#"{"revision":1,"revision":2,"primary":"D","standby":"B"}"#,
        r#"{"revision":1,"primary":"D","standby":"B","grant":true}"#,
        r#"[]"#,
        r#"{"revision":1}"#,
    ] {
        assert_eq!(control.browser(path, bad.as_bytes(), u, t), Err(400));
    }
    assert_eq!(
        control.browser(
            path,
            br#"{"revision":1,"primary":"D","standby":"B"}"#,
            u,
            t + time::Duration::minutes(6)
        ),
        Err(403)
    );
    assert!(control.browser("/api/network/status", b"{}", u, t).is_ok());
    sessions.revoke(&token).unwrap();
    assert!(sessions.lookup(&token, t).is_none())
}
#[test]
fn comparison_requires_a_second_persisted_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().join(name);
    let t = Topology::pilot();
    let authority = key(10);
    let pin = Pin {
        network: "demo".into(),
        controller: "A".into(),
        authority: public(10),
    };
    let old = Roster {
        network: "demo".into(),
        report_keys: t
            .members
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), public(i as u8 + 1)))
            .collect(),
        deployment: t.config,
    };
    let mut new = old.clone();
    new.deployment.generation = 2;
    new.deployment.hosts.insert(
        "Portable".into(),
        Host {
            incarnation: 1,
            kind: "member".into(),
            domain: "portable".into(),
        },
    );
    new.report_keys.insert("Portable".into(), public(7));
    atomic(&file("pin"), &encode(&pin).unwrap()).unwrap();
    let signed = old.sign(&authority).unwrap();
    atomic(
        &file("state"),
        format!(
            "{{\"active\":{}}}",
            String::from_utf8(encode(&signed).unwrap()).unwrap()
        )
        .as_bytes(),
    )
    .unwrap();
    let open = || Ledger::open(&file("pin"), file("state"), file("next")).unwrap();
    let mut l = open();
    let mark = new.mark();
    atomic(
        &file("next"),
        &encode(&new.sign(&authority).unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(l.view()["proposal"], "pending");
    let t = now();
    l.approve(1, &mark.digest, &"u".repeat(22), t).unwrap();
    let boot = l.boot.clone();
    let report = |at, stored| {
        Packet::sign(
            Receipt {
                network: "demo".into(),
                node: "Portable".into(),
                incarnation: 1,
                boot: boot.clone(),
                at_ms: at,
                stored,
            },
            RECEIPT,
            &key(7),
        )
        .unwrap()
    };
    let row = |l: &Ledger| {
        l.view()["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["node"] == "Portable")
            .unwrap()
            .clone()
    };
    l.exchange(report(t, Mark::default()), t).unwrap();
    assert!(row(&open()).get("savedAtMs").is_none());
    l.exchange(report(t + 1, mark.clone()), t + 1).unwrap();
    assert_eq!(row(&open())["savedGeneration"], 2);
    assert!(open().exchange(report(t + 2, mark), t + 2).is_err());
}
#[test]
fn recipient_bound_assignment_and_publisher_state() {
    let secret = [9u8; 32];
    let raw = [
        key(5).public_key().as_ref(),
        &x25519(secret, X25519_BASEPOINT_BYTES),
    ]
    .concat();
    let code = format!("cpub1-{}", URL_SAFE_NO_PAD.encode(raw));
    let id = keys(&code).unwrap().id;
    let a = Assignment {
        id: id.clone(),
        revision: 3,
        relay: "127.0.0.1:27462".into(),
        network: "lab".into(),
        authority: "temporary-network-owner".into(),
        pin: public(7),
        address: "10.10.20.224".into(),
        issued: 200,
    };
    let mut sealed = a.seal(&code).unwrap();
    assert_eq!(
        Assignment::open(&sealed, secret, &code, 300).unwrap().id,
        id
    );
    assert!(Assignment::open(&sealed, secret, &code, 321).is_err());
    assert!(Assignment::open(&sealed, [7; 32], &code, 201).is_err());
    sealed[46] ^= 1;
    assert!(Assignment::open(&sealed, secret, &code, 201).is_err());
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("devices");
    atomic(&path, br#"{"revision":1,"entries":[],"changes":[]}"#).unwrap();
    let mut p = Publishers::open(path.clone(), d.path().join("feed")).unwrap();
    let user = "x".repeat(22);
    p.change(
        1,
        &user,
        100,
        Edit::Enroll {
            name: "Laptop".into(),
            host: "personal".into(),
            code,
        },
    )
    .unwrap();
    for (rev, cmd) in [(2, "enable"), (3, "pause"), (4, "retire")] {
        p.change(
            rev,
            &user,
            101,
            Edit::Decide {
                id: id.clone(),
                action: cmd.into(),
            },
        )
        .unwrap();
    }
    assert!(
        p.change(
            5,
            &user,
            102,
            Edit::Decide {
                id,
                action: "enable".into()
            }
        )
        .is_err()
    );
    assert_eq!(Registry::load(&path).unwrap().revision, 5);
    assert!(!p.view(101, None).to_string().contains("cpub1-"))
}
#[test]
fn single_slot_is_spent_only_once() {
    let item = |name: &str, ids: &[&str]| Resource {
        id: name.into(),
        kind: "service".into(),
        owner: "A".into(),
        revision: "c".repeat(64),
        allowed: ids.iter().map(|id| id.to_string()).collect(),
    };
    let t = Topology::pilot();
    let cat = Catalog {
        generation: 1,
        topology: String::new(),
        domains: t.members.iter().map(|n| (n.clone(), n.clone())).collect(),
        items: vec![
            item("flex", &["B", "C"]),
            item("onlyB", &["B"]),
            item("third", &["B"]),
        ],
    };
    assert!(cat.valid(&t));
    let records = t
        .members
        .iter()
        .map(|id| {
            (
                id.clone(),
                Inventory {
                    node: id.clone(),
                    catalog: cat.binding().unwrap(),
                    observed_at_ms: now(),
                    draining: false,
                    free_slots: 1,
                    accepted: vec![],
                    unsettled: vec![],
                    verified: cat
                        .items
                        .iter()
                        .map(|r| (r.id.clone(), r.revision.clone()))
                        .collect(),
                    handoff: None,
                },
            )
        })
        .collect();
    let result = cat.simulate("A", &records);
    assert_eq!(result[0]["alternate"], "C");
    assert_eq!(result[1]["alternate"], "B");
    assert_eq!(result[2]["reason"], "capacity_exhausted")
}
