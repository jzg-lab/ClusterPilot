use super::*;
use std::fs;

pub(super) struct Fixture {
    dir: PathBuf,
    pub(super) owner: Store,
    pub(super) peers: Vec<Store>,
}

impl Fixture {
    pub(super) fn new() -> Self {
        Self::with_publishers(&["host4"])
    }

    pub(super) fn with_publishers(publishers: &[&str]) -> Self {
        Self::sized(6, 3, publishers)
    }

    pub(super) fn sized(count: usize, managers: usize, publishers: &[&str]) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cp-network-test-{}-{:?}-{}",
            std::process::id(),
            std::thread::current().id(),
            crate::now()
        ));
        fs::create_dir(&dir).unwrap();
        let owner = dir.join("owner");
        store::create(&owner, "lab", None).unwrap();
        let mut owner = Store::open(&owner).unwrap();
        let mut devices = vec![];
        let mut peers = vec![];
        for i in 1..=count {
            let id = format!("host{i}");
            let path = dir.join(&id);
            store::create(&path, "lab", Some((&id, &owner.trust.root))).unwrap();
            let peer = Store::open(&path).unwrap();
            devices.push(
                Enrollment {
                    incarnation: 1,
                    domain: format!("room{i}"),
                    ipv4: format!("10.10.1.{i}").parse().unwrap(),
                    sync: format!("127.0.0.1:800{i}").parse().unwrap(),
                    credential: None,
                }
                .request(&peer)
                .unwrap(),
            );
            peers.push(peer);
        }
        let now = crate::now();
        let plan = Plan {
            network: "lab".into(),
            previous: String::new(),
            version: 1,
            issued_unix: now,
            expires_unix: now + 3600,
            managers: devices[..managers].iter().map(|d| d.id.clone()).collect(),
            contacts: vec![],
            publishers: publishers.iter().map(|id| (*id).to_owned()).collect(),
            devices,
        };
        let signature = owner
            .local
            .sign("genesis", &plan.digest().unwrap())
            .unwrap();
        let d = Decision {
            approval: Approval {
                plan,
                by: String::new(),
                owner: None,
                signature,
            },
            ballot: Ballot::default(),
            votes: vec![],
        };
        owner.commit(d.clone()).unwrap();
        for p in &mut peers {
            p.commit(d.clone()).unwrap();
        }
        Self { dir, owner, peers }
    }

    pub(super) fn next(&self) -> Plan {
        let mut p = self.owner.plan().unwrap().clone();
        p.previous = p.digest().unwrap();
        p.version += 1;
        p
    }
    fn approval(&self, p: Plan) -> Approval {
        let h = p.digest().unwrap();
        let local = &self.peers[0].local;
        let owner = p
            .protected_change(self.owner.plan().unwrap())
            .then(|| self.owner.local.sign("designation", &h).unwrap());
        Approval {
            plan: p,
            by: local.id.clone(),
            signature: local.sign("approval", &h).unwrap(),
            owner,
        }
    }
    fn ballot(&self, counter: u64) -> Ballot {
        Ballot {
            counter,
            proposer: self.peers[0].local.id.clone(),
        }
    }
    pub(super) fn signed(&self, p: Plan, voters: &[usize]) -> Decision {
        let ballot = self.ballot(2);
        let approval = self.approval(p);
        let h = approval.digest().unwrap();
        let votes = voters
            .iter()
            .map(|&i| {
                let peer = &self.peers[i].local;
                Vote {
                    who: peer.id.clone(),
                    signature: peer.sign("accepted", &(&ballot, &h)).unwrap(),
                }
            })
            .collect();
        Decision {
            approval,
            ballot,
            votes,
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn automatic_renewal_binds_one_live_parent_and_cannot_recover_a_role_change() {
    let lab = Fixture::new();
    let manager = &lab.peers[0];
    let original = manager.plan().unwrap();
    let head = &manager.state.head;
    let now = crate::now();
    let next = renewal_plan(manager, head, now).unwrap();
    assert!(only_renews(original, &next));
    assert_eq!(next.previous, head.digest);
    assert_eq!(next.expires_unix, now + 604800);
    assert_eq!(next.devices, original.devices);
    let mut stale = head.clone();
    stale.version += 1;
    assert!(renewal_plan(manager, &stale, now).is_err());
    stale = head.clone();
    stale.digest.push('a');
    assert!(renewal_plan(manager, &stale, now).is_err());
    assert!(renewal_plan(&lab.peers[3], head, now).is_err());
    assert!(renewal_plan(manager, head, original.expires_unix).is_err());
    let mut different = next.clone();
    different.managers.pop();
    assert!(!only_renews(original, &different));
    different = next.clone();
    different.devices.pop();
    assert!(!only_renews(original, &different));
    different = next.clone();
    different.expires_unix = original.expires_unix;
    assert!(!only_renews(original, &different));
    different = next;
    different.publishers.clear();
    assert!(!only_renews(original, &different));
}

#[tokio::test]
async fn automatic_renewal_leaves_an_accepted_contact_change_for_manual_recovery() {
    // One voter suffices for this case. Crash after persisting a vote,
    // before writing the certificate. The next timer must leave it intact.
    let mut lab = Fixture::sized(1, 1, &["host1"]);
    let mut next = lab.next();
    next.contacts.push(Contact {
        id: "host1".into(),
        domain: "room1".into(),
        endpoint: "127.0.0.1:9077".parse().unwrap(),
        relay_only: false,
    });
    let approval = lab.approval(next.clone());
    let old = lab.owner.plan().unwrap();
    let head = Head::of(old).unwrap();
    let prepare = Prepare {
        parent: head.digest.clone(),
        ballot: lab.ballot(1),
    };
    let mut manager = lab.peers.pop().unwrap();
    let from = &manager.local.id;
    let promise = manager
        .state
        .slot
        .promise(from, &prepare, old, &manager.local)
        .unwrap();
    let accept = Accept {
        prepare,
        promises: vec![promise],
        approval,
    };
    manager
        .state
        .slot
        .accept(from, &accept, old, &manager.local)
        .unwrap();
    manager.flush().unwrap();
    let dir = manager.path.clone();
    drop(manager);
    let report = propose(&dir, Proposal::AutoRenew(head.clone()))
        .await
        .unwrap();
    assert_eq!(report["outcome"], "manual_recovery_required");
    assert_eq!(report["head"], json!(head));
    assert_eq!(Store::open(&dir).unwrap().plan().unwrap(), old);
    let recovered = propose(&dir, Proposal::Recover).await.unwrap();
    assert_eq!(recovered["outcome"], "recovered_previous");
    assert_eq!(recovered["decided"], json!(Head::of(&next).unwrap()));
    assert_eq!(Store::open(&dir).unwrap().plan().unwrap(), &next);
}

#[tokio::test]
async fn restart_behind_persisted_time_cannot_reopen_a_renewal_window() {
    let mut lab = Fixture::sized(1, 1, &["host1"]);
    let mut manager = lab.peers.pop().unwrap();
    let dir = manager.path.clone();
    let head = manager.state.head.clone();
    // Simulate a manager that already reached the signed deadline before
    // a restart. Use a genuine signed state, without touching the OS clock.
    manager.state.observed = manager.plan().unwrap().expires_unix;
    manager.flush().unwrap();
    drop(manager);
    let path = dir.join("state.json");
    let before = fs::read(&path).unwrap();
    let err = propose(&dir, Proposal::AutoRenew(head)).await.unwrap_err();
    assert!(err.to_string().contains("clock moved backwards"));
    assert_eq!(fs::read(path).unwrap(), before);
    assert!(!dir.join("00000000000000000002.decision").exists());
}

#[test]
fn old_and_incoming_majorities_must_agree_on_exact_owner_selection() {
    let lab = Fixture::new();
    let mut p = lab.next();
    p.managers = vec!["host4".into(), "host5".into(), "host6".into()];
    for group in [
        &[0, 0, 3, 4][..],
        &[0, 1, 2],
        &[0, 3, 4],
        &[0, 1, 3],
        &[3, 4, 5],
    ] {
        assert!(
            lab.owner
                .verify_next(&lab.signed(p.clone(), group))
                .is_err()
        );
    }
    let valid = lab.signed(p.clone(), &[0, 1, 3, 4]);
    lab.owner.verify_next(&valid).unwrap();
    let mut invalid = valid.clone();
    invalid.approval.owner = None;
    assert!(lab.owner.verify_next(&invalid).is_err());
    let mut wrong = valid;
    wrong.approval.plan.managers.reverse();
    assert!(lab.owner.verify_next(&wrong).is_err());
    p.devices[3].public = STANDARD.encode([68; 32]);
    p.devices[3].incarnation = 2;
    assert!(
        lab.owner
            .verify_next(&lab.signed(p, &[0, 1, 3, 4]))
            .is_err()
    );
}

#[test]
fn overlapping_rounds_recover_accepted_value_even_after_a_restart() {
    let mut lab = Fixture::new();
    let old = lab.owner.plan().unwrap().clone();
    let first = lab.approval(lab.next());
    let mut plan = lab.next();
    plan.devices.pop();
    let conflicting = lab.approval(plan);
    let prep = Prepare {
        parent: old.digest().unwrap(),
        ballot: lab.ballot(1),
    };
    let from = &prep.ballot.proposer;
    let mut promises = Vec::new();
    for p in &mut lab.peers[..2] {
        promises.push(p.state.slot.promise(from, &prep, &old, &p.local).unwrap());
    }
    let accept = Accept {
        prepare: prep.clone(),
        promises,
        approval: first.clone(),
    };
    for p in &mut lab.peers[..2] {
        p.state.slot.accept(from, &accept, &old, &p.local).unwrap();
        p.flush().unwrap();
        let mut other = accept.clone();
        other.approval = conflicting.clone();
        assert!(p.state.slot.accept(from, &other, &old, &p.local).is_err());
    }
    let path = lab.peers[1].path.clone();
    drop(lab.peers.remove(1));
    lab.peers.insert(1, Store::open(&path).unwrap());
    let ballot = Ballot {
        counter: 2,
        proposer: "host3".to_owned(),
    };
    let later = Prepare {
        parent: old.digest().unwrap(),
        ballot,
    };
    let who = &later.ballot.proposer;
    let mut next = Vec::new();
    for p in &mut lab.peers[1..3] {
        next.push(p.state.slot.promise(who, &later, &old, &p.local).unwrap());
    }
    assert_eq!(
        later.required(&old, &next).unwrap(),
        Some(first.digest().unwrap())
    );
    let mut bad_promises = next.clone();
    bad_promises[0].last = None;
    assert!(later.required(&old, &bad_promises).is_err());
    let mut phase2 = Accept {
        prepare: later.clone(),
        promises: next,
        approval: conflicting,
    };
    let p = &mut lab.peers[2];
    assert!(p.state.slot.accept(who, &phase2, &old, &p.local).is_err());
    assert!(p.state.slot.promise(from, &prep, &old, &p.local).is_err());
    phase2.approval = first;
    p.state.slot.accept(who, &phase2, &old, &p.local).unwrap();
}

#[test]
fn history_rejects_reused_identity_credentials_network_and_address() {
    let lab = Fixture::new();
    let mut a = lab.next();
    a.devices[4].credential = Some(crate::membership::Member {
        id: "trial".into(),
        pubkey: STANDARD.encode([7; 32]),
        created_at_unix: a.issued_unix,
        expiry_unix: a.expires_unix,
    });
    assert!(validate(&lab.owner, &a, None).is_err());
    let d = &a.devices[4];
    a.devices[4] = Enrollment {
        incarnation: d.incarnation,
        domain: d.domain.clone(),
        ipv4: d.ipv4,
        sync: d.sync,
        credential: d.credential.clone(),
    }
    .request(&lab.peers[4])
    .unwrap();
    validate(&lab.owner, &a, None).unwrap();
    let mut bad = a.clone();
    bad.devices[3].credential = bad.devices[4].credential.clone();
    assert!(validate(&lab.owner, &bad, None).is_err());
    bad = a.clone();
    bad.network = "other".into();
    assert!(validate(&lab.owner, &bad, None).is_err());
    bad = a.clone();
    bad.devices[4].ipv4 = bad.devices[2].ipv4;
    assert!(validate(&lab.owner, &bad, None).is_err());
    bad = a.clone();
    bad.devices[3].sync = "8.8.8.8:443".parse().unwrap();
    assert!(validate(&lab.owner, &bad, None).is_err());
    bad = a.clone();
    bad.devices[4].public = bad.devices[5].public.clone();
    assert!(validate(&lab.owner, &bad, None).is_err());
    bad = a.clone();
    bad.managers.clear();
    assert!(validate(&lab.owner, &bad, None).is_err());
    let mut history = lab.owner.history.clone();
    history.remember(&a);
    let mut b = a.clone();
    b.previous = a.digest().unwrap();
    b.version += 1;
    b.devices[4].credential = None;
    history.check(Some(&a), &b).unwrap();
    history.remember(&b);
    let mut c = b.clone();
    c.previous = b.digest().unwrap();
    c.version += 1;
    c.devices[5].credential = a.devices[4].credential.clone();
    assert!(history.check(Some(&b), &c).is_err());
    c.devices[5].credential = None;
    c.devices[4].incarnation += 1;
    assert!(history.check(Some(&b), &c).is_err());
    c.devices[4].public = STANDARD.encode([17; 32]);
    history.check(Some(&b), &c).unwrap();
}

#[test]
fn no_receipt_for_the_wrong_version_or_changed_key() {
    let lab = Fixture::new();
    let ack = lab.peers[0].receipt().unwrap();
    ack.verify(lab.owner.plan().unwrap()).unwrap();
    assert!(ack.verify(&lab.next()).is_err());
    let mut wrong = ack.clone();
    wrong.who = "host2".into();
    assert!(wrong.verify(lab.owner.plan().unwrap()).is_err());
    let mut wrong = ack;
    wrong.incarnation += 1;
    assert!(wrong.verify(lab.owner.plan().unwrap()).is_err());
}

#[test]
fn crash_recovery_finishes_one_decision_but_missing_history_fails_closed() {
    let mut lab = Fixture::new();
    let next = lab.signed(lab.next(), &[0, 1]);
    let path = lab.peers[3].path.clone();
    drop(lab.peers.remove(3));
    let file = path.join("00000000000000000002.decision");
    write_json(&file, &next).unwrap();
    assert_eq!(Store::open(&path).unwrap().state.head.version, 2);
    fs::remove_file(file).unwrap();
    assert!(Store::open(&path).is_err());
    let other = lab.peers.pop().unwrap();
    let path = other.path.clone();
    drop(other);
    let mut data: Value = decode(&path.join("state.json")).unwrap();
    data["data"]["observed"] = json!(0);
    write_json(&path.join("state.json"), &data).unwrap();
    assert!(Store::open(&path).is_err());
}

#[test]
fn overlay_filter_never_extends_device_or_publication_expiry() {
    let lab = Fixture::new();
    let now = crate::now();
    // Only host4 is a publisher. The other control-only registrations
    // must not become eligible by dropping their mesh credentials.
    let local = &lab.peers[3].local;
    let mut p = lab.next();
    let old = p.devices[1].ipv4;
    p.devices[1].credential = Some(crate::membership::Member {
        id: "bounded".into(),
        pubkey: STANDARD.encode([12; 32]),
        created_at_unix: p.issued_unix,
        expiry_unix: now + 30,
    });
    let view = p.ingress(local, now).unwrap();
    let peers = view["sources"].as_array().unwrap();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0]["ipv4"], json!(old));
    assert_eq!(peers[0]["expires_unix"], now + 30);
    assert_eq!(
        p.ingress(&lab.peers[0].local, now).unwrap()["sources"],
        json!([])
    );
    assert_eq!(
        p.ingress(&lab.peers[1].local, now + 30).unwrap()["sources"],
        json!([])
    );
    let after = p.ingress(local, now + 30).unwrap();
    assert!(
        !after["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["ipv4"] == json!(old))
    );
    assert_eq!(
        p.ingress(local, p.expires_unix).unwrap()["sources"],
        json!([])
    );
    p.devices.remove(1);
    assert!(
        !p.ingress(local, now).unwrap()["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["ipv4"] == json!(old))
    );
    assert!(p.ingress(&lab.peers[1].local, now).is_err());
}

#[test]
fn one_expired_credential_does_not_block_unrelated_changes_or_regain_access() {
    let lab = Fixture::new();
    let mut first = lab.next();
    let expires = first.issued_unix + 15;
    for i in [4usize, 5] {
        let d = &first.devices[i];
        first.devices[i] = Enrollment {
            incarnation: d.incarnation,
            domain: d.domain.clone(),
            ipv4: d.ipv4,
            sync: d.sync,
            credential: Some(crate::membership::Member {
                id: format!("trial-{i}"),
                pubkey: STANDARD.encode([i as u8; 32]),
                created_at_unix: first.issued_unix,
                expiry_unix: if i == 4 { expires } else { first.expires_unix },
            }),
        }
        .request(&lab.peers[i])
        .unwrap();
    }
    validate(&lab.owner, &first, None).unwrap();
    let mut h = lab.owner.history.clone();
    h.remember(&first);
    let mut next = first.clone();
    next.version += 1;
    next.previous = first.digest().unwrap();
    next.issued_unix = expires;
    next.devices[5].ipv4 = "10.10.2.6".parse().unwrap();
    next.check("lab", &lab.owner.trust.root).unwrap();
    h.check(Some(&first), &next).unwrap();
    let published = next.policy();
    let rows = published.projection(expires);
    assert_eq!(rows.len(), 1);
    assert!(rows.contains_key("trial-5"));
    assert!(
        next.contacts_for(
            &lab.peers[4].local,
            Some(&STANDARD.encode([4; 32])),
            expires
        )
        .is_err()
    );
    let mut backdated = first.clone();
    backdated.issued_unix = expires;
    assert!(
        lab.owner
            .history
            .check(lab.owner.current(), &backdated)
            .is_err()
    );
    next.devices[4].credential.as_mut().unwrap().expiry_unix += 60;
    assert!(h.check(Some(&first), &next).is_err());
}
