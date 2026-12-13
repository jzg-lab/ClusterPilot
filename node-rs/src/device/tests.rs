use super::{policy::*, state_io::*, store::*};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use std::{fs, path::PathBuf};

fn signer() -> Ed25519KeyPair {
    let private = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    Ed25519KeyPair::from_pkcs8(private.as_ref()).unwrap()
}
fn public(k: &Ed25519KeyPair) -> String {
    STANDARD.encode(k.public_key())
}
fn sample() -> Roster {
    Roster {
        network: "trial".into(),
        version: 1,
        issued_unix: 100,
        expires_unix: 100 + WEEK,
        devices: ["Mac", "C", "Peer"]
            .into_iter()
            .map(|id| Device {
                id: id.into(),
                public: public(&signer()),
                expires_unix: 100 + WEEK,
            })
            .collect(),
        routes: ["Mac", "Peer"]
            .into_iter()
            .map(|source| Route {
                source: source.into(),
                target: "C".into(),
                service: "node-read-v1".into(),
            })
            .collect(),
    }
}

#[test]
fn enrollment_scope_duplicate_and_clock() {
    let root = public(&signer());
    let roster = sample();
    let good = |r: Roster, now| {
        Publication::next(r, None)
            .validate(None, "trial", &root, now)
            .is_ok()
    };
    assert!(good(roster.clone(), 100));
    assert!(good(roster.clone(), 99 + WEEK));
    assert!(!good(roster.clone(), 100 + WEEK));
    assert!(!good(roster.clone(), 99));
    let mut r = roster.clone();
    r.expires_unix += 1;
    assert!(!good(r, 100));
    let mut r = roster.clone();
    r.network = "other".into();
    assert!(!good(r, 100));
    let mut r = roster.clone();
    r.devices[1].public = root.clone();
    assert!(!good(r, 100));
    let mut r = roster.clone();
    r.devices[1].public = r.devices[2].public.clone();
    assert!(!good(r, 100));
    let mut r = roster.clone();
    r.devices[1].id = "Peer".into();
    assert!(!good(r, 100));
    let mut r = roster.clone();
    r.routes.push(r.routes[0].clone());
    assert!(!good(r, 100));
    let mut r = roster.clone();
    r.routes[0].target = "Mac".into();
    assert!(!good(r, 100));
    let mut r = roster.clone();
    r.routes[0].target = "Agent".into();
    assert!(!good(r, 100));
    let mut r = roster.clone();
    r.routes[0].service = "*".into();
    assert!(!good(r, 100));
    let mut r = roster.clone();
    r.devices[0].expires_unix = 101;
    let p = Publication::next(r, None);
    assert!(p.binding(&roster.routes[0], &root, 100).is_ok());
    assert!(p.binding(&roster.routes[0], &root, 101).is_err());
    assert!(p.binding(&roster.routes[1], &root, 101).is_ok());
}

#[test]
fn route_generation_survives_unrelated_change_but_not_reauthorization() {
    let root = public(&signer());
    let r = sample();
    let first = Publication::next(r.clone(), None);
    let mut removed = r.clone();
    removed.version = 2;
    removed.routes.remove(0);
    let second = Publication::next(removed, Some(&first));
    let mut renewed = r.clone();
    renewed.version = 3;
    let third = Publication::next(renewed.clone(), Some(&second));
    assert!(third.validate(Some(&first), "trial", &root, 101).is_ok());
    let same = |p: &Publication, i| {
        first.binding(&r.routes[i], &root, 102).unwrap()
            == p.binding(&r.routes[i], &root, 102).unwrap()
    };
    assert!(same(&second, 1) && same(&third, 1));
    assert!(!same(&third, 0));
    let mut rollback = third.clone();
    rollback.since[0] = 1;
    assert!(
        rollback
            .validate(Some(&second), "trial", &root, 102)
            .is_err()
    );
    let mut changed = r.routes[0].clone();
    changed.service = "something-else".into();
    assert!(third.binding(&changed, &root, 102).is_err());
    let mut other = third.clone();
    other.roster.network = "other".into();
    assert!(!same(&other, 0));
    renewed.version = 4;
    renewed.devices[0].public = public(&signer());
    let fourth = Publication::next(renewed, Some(&third));
    assert!(fourth.validate(Some(&third), "trial", &root, 105).is_ok());
    assert!(same(&fourth, 1) && !same(&fourth, 0));
    let mut reverted = r.clone();
    reverted.version = 5;
    assert!(
        Publication::next(reverted, Some(&fourth))
            .validate(Some(&fourth), "trial", &root, 107)
            .is_err()
    );
}

#[test]
fn signed_context_includes_retirements_and_version() {
    let issuer = signer();
    let root = public(&issuer);
    let mut publication = Publication::next(sample(), None).sign(&issuer).unwrap();
    publication.verify(&root).unwrap();
    assert!(publication.verify(&public(&signer())).is_err());
    publication.body.roster.version = 3;
    assert!(publication.verify(&root).is_err());
    publication.body.roster.version = 1;
    publication.body.retired.insert(public(&signer()));
    assert!(publication.verify(&root).is_err());
}

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn locked_directory_fails_closed_then_reopens_without_new_identity() {
    let root = public(&signer());
    let temp = Temp(std::env::temp_dir().join(format!("cp-locked-{}", root.replace('/', "_"))));
    create(&temp.0, "limited", None).unwrap();
    let owner = Store::open(&temp.0).unwrap();
    let original = owner.identity.public.clone();
    assert!(matches!(Store::open(&temp.0), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    drop(owner);
    assert_eq!(Store::open(&temp.0).unwrap().identity.public, original);
}

#[test]
fn protected_endpoint_excludes_shared_listener_and_wrong_roles() {
    use super::DeviceReads;
    let management = "127.0.0.1:7411".parse().unwrap();
    let template = serde_json::json!({
        "source": "B", "listen": 7412, "directory": "/trial/C",
        "network": "limited", "authority": public(&signer())
    });
    let accepts = |v| {
        serde_json::from_value::<DeviceReads>(v).is_ok_and(|d| d.validate("C", management).is_ok())
    };
    assert!(accepts(template.clone()));
    for (field, invalid) in [
        ("source", "A".into()),
        ("source", "C".into()),
        ("listen", 7411.into()),
        ("listen", 0.into()),
        ("directory", "relative".into()),
        ("network", "".into()),
        ("authority", "bad".into()),
        ("upstream", 7999.into()),
    ] {
        let mut candidate = template.clone();
        candidate[field] = invalid;
        assert!(!accepts(candidate));
    }
}

#[test]
fn authority_refresh_keeps_revocations_and_absolute_expiries() {
    let temp = Temp(
        std::env::temp_dir().join(format!("cp-issuer-{}", public(&signer()).replace('/', "_"))),
    );
    create(&temp.0, "trial", None).unwrap();
    let mut state = Store::open(&temp.0).unwrap();
    let mut r = sample();
    r.devices[2].expires_unix = 1100;
    state.publish(r.clone(), 100).unwrap();
    assert_eq!(state.refresh(120, None).unwrap()["version"], 1);
    assert!(state.refresh(121, Some(("Mac", 2))).is_err());
    assert!(state.refresh(121, Some(("Unknown", 1))).is_err());
    assert_eq!(state.refresh(122, Some(("Mac", 1))).unwrap()["version"], 2);
    assert_eq!(state.refresh(1022, None).unwrap()["routes"], 1);
    assert_eq!(state.refresh(1100, None).unwrap()["routes"], 0);
    drop(state);
    let mut state = Store::open(&temp.0).unwrap();
    assert_eq!(state.refresh(2500, None).unwrap()["devices"], 1);
    assert!(state.refresh(2499, None).is_err());
    let p = &state.current.as_ref().unwrap().body;
    assert_eq!(p.retired.len(), 2);
    assert_eq!(p.roster.devices[0].expires_unix, 100 + WEEK);
    assert_eq!(p.roster.expires_unix - p.roster.issued_unix, WEEK);
    assert_eq!(state.refresh(100 + WEEK, None).unwrap()["devices"], 0);
}

#[test]
fn cold_store_rejects_equal_revision_fork_and_deleted_history() {
    let issuer = signer();
    let root = public(&issuer);
    let temp = Temp(std::env::temp_dir().join(format!("cp-device-{}", root.replace('/', "_"))));
    fs::create_dir(&temp.0).unwrap();
    let dir = temp.0.join("node");
    let key_file = temp.0.join("authority.pub");
    put(&key_file, root.as_bytes()).unwrap();
    create(&dir, "trial", Some(("C", &key_file))).unwrap();
    let mut r = sample();
    r.devices[1].public = Store::open(&dir).unwrap().identity.public;
    let sign = |r: Roster| Publication::next(r, None).sign(&issuer).unwrap();
    {
        let mut st = Store::open(&dir).unwrap();
        st.apply(sign(r.clone()), 100).unwrap();
        st.apply(sign(r.clone()), 100).unwrap();
        assert!(st.binding(&r.routes[0], false, 100).is_ok());
        assert!(st.binding(&r.routes[0], true, 100).is_err());
        assert!(st.publish(r.clone(), 100).is_err());
        let mut f = r.clone();
        f.routes.pop();
        assert!(st.apply(sign(f), 100).is_err());
    }
    let old = fs::read(dir.join("current.signed")).unwrap();
    let p = Publication::next(r.clone(), None);
    r.version = 2;
    r.devices.remove(0);
    r.routes.remove(0);
    Store::open(&dir)
        .unwrap()
        .apply(Publication::next(r, Some(&p)).sign(&issuer).unwrap(), 110)
        .unwrap();
    assert!(Store::open(&dir).unwrap().status(109).is_err());
    assert!(Store::open(&dir).unwrap().status(100 + WEEK).is_err());
    assert!(Store::open(&dir).unwrap().status(120).is_err());
    put(&dir.join("current.signed"), &old).unwrap();
    assert!(Store::open(&dir).is_err());
    fs::remove_file(dir.join("current.signed")).unwrap();
    assert!(Store::open(&dir).is_err());
}
