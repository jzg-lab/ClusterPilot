//! Offline publication and cold-start materialization for dedicated EasyTier contacts.
//! No EasyTier secret, network management credential or RPC access belongs in this tool.
#![forbid(unsafe_code)]
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{
    digest,
    rand::SystemRandom,
    signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    env,
    fs::{self, File},
    io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};
use time::OffsetDateTime;

#[path = "clusterpilot-membership/review.rs"]
mod review;

#[path = "clusterpilot-membership/renew.rs"]
mod renew;

const PREFIX: &[u8] = b"clusterpilot membership v1\0";
#[path = "shared/state_io.rs"]
mod state_io;
use state_io::*;

// This profile deliberately has no field for a secret, proxy CIDR, relay or group grant.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Member {
    id: String,
    pubkey: String,
    created_at_unix: i64,
    expiry_unix: i64,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    network: String,
    version: u64,
    issued_unix: i64,
    expires_unix: i64,
    members: Vec<Member>,
}
impl Policy {
    fn check(&self, network: &str, now: i64) -> Result<()> {
        if !id(network) || self.network != network || self.version == 0 {
            return Err(bad("wrong network or version"));
        }
        if self.issued_unix <= 0
            || self.issued_unix > now
            || self.expires_unix <= now
            || self.expires_unix.saturating_sub(self.issued_unix) > 7 * 86_400
        {
            return Err(bad("publication outside validity window"));
        }
        let mut ids = HashSet::new();
        let mut keys = HashSet::new();
        for m in &self.members {
            if !id(&m.id) || !ids.insert(&m.id) || !keys.insert(key(&m.pubkey)?) {
                return Err(bad("duplicate or invalid member"));
            }
            if m.created_at_unix <= 0
                || m.created_at_unix > self.issued_unix
                || m.expiry_unix <= self.issued_unix
            {
                return Err(bad("invalid member lifetime"));
            }
        }
        Ok(())
    }
    fn message(&self) -> Result<Vec<u8>> {
        let mut out = PREFIX.to_vec();
        serde_json::to_writer(&mut out, self)?;
        Ok(out)
    }
    fn projection(&self, now: i64) -> BTreeMap<&str, Value> {
        self.members
            .iter()
            .filter(|m| m.expiry_unix > now)
            .map(|m| {
                (
                    m.id.as_str(),
                    json!({
                        "pubkey":m.pubkey,"groups":[],"allow_relay":false,"allowed_proxy_cidrs":[],
                        "reusable":false,"created_at_unix":m.created_at_unix,
                        "expiry_unix":m.expiry_unix.min(self.expires_unix)
                    }),
                )
            })
            .collect()
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Signed {
    policy: Policy,
    signature: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Trust {
    public: String,
    network: String,
    contact: Option<String>,
}
impl Signed {
    fn verify(&self, t: &Trust) -> Result<()> {
        let sig = STANDARD
            .decode(&self.signature)
            .map_err(|_| bad("malformed signature"))?;
        UnparsedPublicKey::new(&ED25519, key(&t.public)?)
            .verify(&self.policy.message()?, &sig)
            .map_err(|_| bad("signature mismatch"))?;
        if self.policy.network != t.network {
            return Err(bad("wrong network"));
        }
        Ok(())
    }
    fn digest(&self) -> Result<String> {
        Ok(STANDARD.encode(digest::digest(&digest::SHA256, &self.policy.message()?)))
    }
    fn receipt(&self, t: &Trust, stage: &str) -> Result<Value> {
        Ok(
            json!({"contact":t.contact,"network":t.network,"version":self.policy.version,
            "digest":self.digest()?,"stage":stage,"expires_unix":self.policy.expires_unix}),
        )
    }
}

// The upstream CLI omits public keys. Treat this check only as evidence of the
// metadata visible to the running contact, never a proof of key rotation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuntimeList {
    credentials: Vec<RuntimeGrant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuntimeGrant {
    credential_id: String,
    groups: Vec<String>,
    allow_relay: bool,
    expiry_unix: i64,
    allowed_proxy_cidrs: Vec<String>,
    reusable: bool,
}

impl RuntimeList {
    fn matches(&self, policy: &Policy, now: i64) -> bool {
        let expected = policy.projection(now);
        let mut seen = HashSet::new();
        self.credentials.len() == expected.len()
            && self.credentials.iter().all(|row| {
                let id = row.credential_id.as_str();
                seen.insert(id)
                    && row.groups.is_empty()
                    && !row.allow_relay
                    && row.allowed_proxy_cidrs.is_empty()
                    && !row.reusable
                    && expected
                        .get(id)
                        .is_some_and(|p| p["expiry_unix"].as_i64() == Some(row.expiry_unix))
            })
    }
}
// The highest numbered signed record is authoritative. A missing or damaged
// latest record must never silently authorize an older projection.
struct Store<'a> {
    dir: &'a Path,
    trust: Trust,
    _lock: File,
}
impl<'a> Store<'a> {
    fn create(dir: &'a Path, trust: Trust) -> Result<Self> {
        key(&trust.public)?;
        if !id(&trust.network) || trust.contact.as_ref().is_some_and(|c| !id(c)) {
            return Err(bad("invalid network or contact"));
        }
        fs::DirBuilder::new().mode(0o700).create(dir)?;
        write_json(&dir.join("trust.json"), &trust)?;
        write_json(&dir.join("observed-unix.json"), &0_i64)?;
        Self::open(dir)
    }
    fn open(dir: &'a Path) -> Result<Self> {
        let lock = File::open(dir)?;
        if lock.metadata()?.permissions().mode() & 0o077 != 0 {
            return Err(bad("state directory must be private"));
        }
        lock.try_lock().map_err(io::Error::from)?;
        Ok(Self {
            dir,
            trust: decode(&dir.join("trust.json"))?,
            _lock: lock,
        })
    }
    // A suspended VM may resume with a stale clock. Remember even a failed
    // expiry check, so a restart or backwards adjustment cannot revive it.
    // This cannot detect restoring the entire folder from an old snapshot.
    fn check_clock(&self, now: i64) -> Result<()> {
        let file = self.dir.join("observed-unix.json");
        let high = decode::<i64>(&file)?;
        if high < 0 || now <= 0 || now < high {
            return Err(bad("contact clock moved backwards"));
        }
        if high != now {
            write_json(&file, &now)?;
        }
        Ok(())
    }
    fn path(&self, version: u64) -> PathBuf {
        self.dir.join(format!("{version:020}.signed"))
    }
    fn latest(&self) -> Result<Option<Signed>> {
        let mut highest = 0;
        for e in fs::read_dir(self.dir)? {
            let name = e?.file_name();
            if let Some(s) = name.to_string_lossy().strip_suffix(".signed") {
                let v = s.parse::<u64>().map_err(|_| bad("invalid record name"))?;
                if v == 0 || s != format!("{v:020}") {
                    return Err(bad("invalid record name"));
                }
                highest = highest.max(v);
            }
        }
        let floor = self.dir.join("floor.json");
        let seen = if floor.try_exists()? {
            decode::<u64>(&floor)?
        } else {
            0
        };
        if seen > highest || (highest > 0 && seen == 0) {
            return Err(bad("incomplete version history"));
        }
        if highest == 0 {
            return Ok(None);
        }
        let record: Signed = decode(&self.path(highest))?;
        record.verify(&self.trust)?;
        if record.policy.version != highest {
            return Err(bad("record version mismatch"));
        }
        if highest > seen {
            write_json(&floor, &highest)?
        }
        Ok(Some(record))
    }
    fn accept(&self, next: &Signed, now: i64, first: bool) -> Result<()> {
        next.verify(&self.trust)?;
        self.check_clock(now)?;
        next.policy.check(&self.trust.network, now)?;
        let v = next.policy.version;
        if let Some(prev) = self.latest()? {
            if v < prev.policy.version {
                return Err(bad("version rollback"));
            }
            if next.policy.issued_unix < prev.policy.issued_unix {
                return Err(bad("publication clock moved backwards"));
            }
            if v == prev.policy.version {
                if next.signature != prev.signature {
                    return Err(bad("conflicting publication"));
                }
                return File::open(self.dir)?.sync_all();
            }
        } else if first {
            // Initialization is explicit. A contact missing its floor cannot bootstrap during apply.
            write_json(&self.dir.join("floor.json"), &v)?;
        } else {
            return Err(bad("missing local state"));
        }
        write_json(&self.path(v), next)?;
        write_json(&self.dir.join("floor.json"), &v)
    }
    fn render(&self, now: i64, check_only: bool) -> Result<Value> {
        if self.trust.contact.is_none() {
            return Err(bad("contact store required"));
        }
        let record = self.latest()?.ok_or_else(|| bad("missing publication"))?;
        self.check_clock(now)?;
        record.policy.check(&self.trust.network, now)?;
        let projection = record.policy.projection(now);
        let file = self.dir.join("members.json");
        if check_only {
            if read(&file)? != serde_json::to_vec(&projection)? {
                return Err(bad("projection differs from publication"));
            }
        } else {
            write_json(&file, &projection)?
        }
        let mut report = record.receipt(
            &self.trust,
            if check_only {
                "checked_file"
            } else {
                "rendered"
            },
        )?;
        report["active_members"] = json!(projection.len());
        Ok(report)
    }
}

fn run(args: &[String]) -> Result<Value> {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    match args {
        [cmd, dir, net] if cmd == "keygen" => {
            let private = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                .map_err(|_| bad("key generation failed"))?;
            let pair =
                Ed25519KeyPair::from_pkcs8(private.as_ref()).map_err(|_| bad("invalid key"))?;
            let public = STANDARD.encode(pair.public_key());
            let s = Store::create(
                Path::new(dir),
                Trust {
                    public: public.clone(),
                    network: net.clone(),
                    contact: None,
                },
            )?;
            put(&s.dir.join("signer.pk8"), private.as_ref())?;
            put(&s.dir.join("public.key"), public.as_bytes())?;
            write_json(&s.dir.join("floor.json"), &0)?;
            Ok(json!({"stage":"created","network":net}))
        }
        [cmd, dir, input] if cmd == "sign" => {
            let s = Store::open(Path::new(dir))?;
            if s.trust.contact.is_some() {
                return Err(bad("signer store required"));
            }
            let policy: Policy = decode(Path::new(input))?;
            policy.check(&s.trust.network, now)?;
            let pair = Ed25519KeyPair::from_pkcs8(&read(&s.dir.join("signer.pk8"))?)
                .map_err(|_| bad("invalid signing key"))?;
            let signature = STANDARD.encode(pair.sign(&policy.message()?));
            let record = Signed { policy, signature };
            let first = decode::<u64>(&s.dir.join("floor.json"))? == 0;
            s.accept(&record, now, first)?;
            record.receipt(&s.trust, "published")
        }
        [cmd, dir, net, contact, public, input] if cmd == "init" => {
            let public = String::from_utf8(read(Path::new(public))?)
                .map_err(|_| bad("invalid public key"))?;
            let t = Trust {
                public: public.trim().to_string(),
                network: net.clone(),
                contact: Some(contact.clone()),
            };
            let record: Signed = decode(Path::new(input))?;
            record.verify(&t)?;
            record.policy.check(net, now)?;
            let s = Store::create(Path::new(dir), t)?;
            s.accept(&record, now, true)?;
            s.render(now, false)
        }
        [cmd, dir, input] if cmd == "apply" => {
            let s = Store::open(Path::new(dir))?;
            if s.trust.contact.is_none() {
                return Err(bad("contact store required"));
            }
            s.accept(&decode(Path::new(input))?, now, false)?;
            s.render(now, false)
        }
        [cmd, dir, inventory] if cmd == "review" => {
            review::run(Path::new(dir), Path::new(inventory))
        }
        [cmd, dir, expected] if cmd == "renew" => renew::renew(Path::new(dir), expected, now),
        [cmd, dir, expected] if cmd == "guard" => renew::guard(Path::new(dir), expected, now),
        [cmd, dir] if cmd == "latest" => {
            let store = Store::open(Path::new(dir))?;
            let latest = store.latest()?.ok_or_else(|| bad("missing publication"))?;
            store.check_clock(now)?;
            latest.policy.check(&store.trust.network, now)?;
            latest.receipt(&store.trust, "verified")
        }
        [cmd, dir] if cmd == "observe" => {
            let rows: RuntimeList = serde_json::from_slice(&bounded(io::stdin().lock())?)
                .map_err(|_| bad("unexpected EasyTier credential list"))?;
            let s = Store::open(Path::new(dir))?;
            let now = OffsetDateTime::now_utc().unix_timestamp();
            let mut receipt = s.render(now, true)?;
            let record = s.latest()?.ok_or_else(|| bad("missing publication"))?;
            if !rows.matches(&record.policy, now) {
                return Err(bad("runtime member metadata differs from publication"));
            }
            receipt["stage"] = json!("runtime_metadata_match");
            receipt["observed_unix"] = json!(now);
            receipt["public_keys_verified_by_rpc"] = json!(false);
            Ok(receipt)
        }
        [cmd, dir] if cmd == "render" || cmd == "check" => {
            Store::open(Path::new(dir))?.render(now, cmd == "check")
        }
        _ => Err(bad(
            "usage: clusterpilot-membership keygen DIR NETWORK | sign DIR POLICY | init DIR NETWORK CONTACT PUBLIC SIGNED | apply DIR SIGNED | render DIR | check DIR | observe DIR | review SIGNER_DIR INVENTORY | latest DIR | renew SIGNER_DIR DIGEST | guard DIR DIGEST",
        )),
    }
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let report = run(&args)?;
    println!("{}", report);
    if report.get("all_metadata_match") == Some(&Value::Bool(false)) {
        std::process::exit(3);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn tmp() -> Temp {
        Temp(env::temp_dir().join(format!(
            "cp-mbr-{}-{}",
            std::process::id(),
            OffsetDateTime::now_utc().unix_timestamp_nanos()
        )))
    }
    pub(super) fn signer() -> Ed25519KeyPair {
        let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(bytes.as_ref()).unwrap()
    }
    pub(super) fn policy() -> Policy {
        Policy {
            network: "lab".into(),
            version: 1,
            issued_unix: 100,
            expires_unix: 120,
            members: vec![Member {
                id: "C".into(),
                pubkey: STANDARD.encode([1; 32]),
                created_at_unix: 90,
                expiry_unix: 180,
            }],
        }
    }
    pub(super) fn sign(policy: Policy, pair: &Ed25519KeyPair) -> Signed {
        let signature = STANDARD.encode(pair.sign(&policy.message().unwrap()));
        Signed { policy, signature }
    }
    fn trust(pair: &Ed25519KeyPair) -> Trust {
        Trust {
            network: "lab".into(),
            contact: Some("D".into()),
            public: STANDARD.encode(pair.public_key()),
        }
    }

    #[test]
    fn signatures_scope_and_fail_closed_input() {
        let pair = signer();
        let authority = trust(&pair);
        let mut published = sign(policy(), &pair);
        published.verify(&authority).unwrap();
        assert!(sign(policy(), &signer()).verify(&authority).is_err());
        published.policy.members.clear();
        assert!(published.verify(&authority).is_err());
        let mut p = policy();
        assert!(p.check("different", 100).is_err());
        assert!(p.check("lab", 99).is_err());
        assert!(p.check("lab", 120).is_err());
        p.members.push(p.members[0].clone());
        p.members[1].id = "Mac".into();
        assert!(p.check("lab", 100).is_err());
        p.members[1].pubkey = STANDARD.encode([2; 32]);
        p.members[1].id = "C".into();
        assert!(p.check("lab", 100).is_err());
        let mut payload = serde_json::to_value(policy()).unwrap();
        payload["members"][0]["secret"] = json!("must-not-accept");
        assert!(serde_json::from_value::<Policy>(payload).is_err());
    }
    #[test]
    fn validity_has_a_fixed_exclusive_end() {
        let mut p = policy();
        p.expires_unix = 100 + 604_800;
        assert!(p.check("lab", 99).is_err());
        assert!(p.check("lab", 100).is_ok());
        assert!(p.check("lab", p.expires_unix - 1).is_ok());
        assert!(p.check("lab", p.expires_unix).is_err());
        p.expires_unix += 1;
        assert!(p.check("lab", 100).is_err());
        p.expires_unix = i64::MAX;
        assert!(p.check("lab", 110).is_err());
        p.issued_unix = i64::MIN;
        assert!(p.check("lab", 110).is_err());
    }
    #[test]
    fn old_grants_expire_even_before_the_next_publication() {
        let mut p = policy();
        let fields = p.projection(100);
        assert_eq!(fields["C"]["expiry_unix"], 120);
        assert_eq!(fields["C"]["allow_relay"], false);
        assert_eq!(fields["C"]["reusable"], false);
        assert!(fields["C"].get("secret").is_none());
        p.members[0].expiry_unix = 104;
        assert!(p.projection(104).is_empty());
    }
    #[test]
    fn runtime_list_requires_exact_ids_expiry_and_grants() {
        let mut p = policy();
        let fields = json!({"credential_id":"C","groups":[],"allow_relay":false,
                            "expiry_unix":120,"allowed_proxy_cidrs":[],"reusable":false});
        let view = |items: Value| {
            serde_json::from_value::<RuntimeList>(json!({"credentials":items})).unwrap()
        };
        assert!(view(json!([fields])).matches(&p, 102));
        for (k, v) in [
            ("allow_relay", json!(true)),
            ("reusable", json!(true)),
            ("groups", json!(["dev"])),
            ("expiry_unix", json!(121)),
            ("allowed_proxy_cidrs", json!(["192.0.2.0/24"])),
            ("credential_id", json!("X")),
        ] {
            let mut wrong = fields.clone();
            wrong[k] = v;
            assert!(!view(json!([wrong])).matches(&p, 102));
        }
        let mut other = p.members[0].clone();
        other.id = "Mac".into();
        p.members.push(other);
        assert!(!view(json!([fields, fields])).matches(&p, 102));
        assert!(!view(json!([])).matches(&p, 102));
        p.members.clear();
        assert!(view(json!([])).matches(&p, 102));
    }
    #[test]
    fn time_floor_survives_expiry_restart_and_clock_rollback() {
        let dir = tmp();
        let pair = signer();
        let s = Store::create(&dir.0, trust(&pair)).unwrap();
        let v1 = sign(policy(), &pair);
        s.accept(&v1, 101, true).unwrap();
        s.render(110, false).unwrap();
        s.render(110, true).unwrap();
        assert!(s.render(109, false).is_err());
        assert!(s.render(120, false).is_err());
        drop(s);
        let s = Store::open(&dir.0).unwrap();
        assert!(s.render(119, true).is_err());
        assert!(s.accept(&v1, 119, false).is_err());
        let mut renewed = policy();
        renewed.version = 2;
        renewed.issued_unix = 110;
        renewed.expires_unix = 135;
        let v2 = sign(renewed, &pair);
        assert!(s.accept(&v2, 115, false).is_err());
        s.accept(&v2, 121, false).unwrap();
        s.render(121, false).unwrap();
        let clock = dir.0.join("observed-unix.json");
        fs::write(&clock, b"invalid").unwrap();
        assert!(s.render(122, true).is_err());
        fs::remove_file(clock).unwrap();
        assert!(s.render(122, false).is_err());
        assert!(s.accept(&v2, 122, false).is_err());
    }

    #[test]
    fn restart_floor_replay_repair_and_missing_record() {
        let dir = tmp();
        let pair = signer();
        let s = Store::create(&dir.0, trust(&pair)).unwrap();
        assert!(Store::open(&dir.0).is_err());
        let v1 = sign(policy(), &pair);
        s.accept(&v1, 101, true).unwrap();
        s.render(101, false).unwrap();
        let original = fs::read(dir.0.join("members.json")).unwrap();
        let mut p = policy();
        p.members.clear();
        assert!(s.accept(&sign(p.clone(), &pair), 101, false).is_err());
        p.version = 2;
        let mut shifted = p.clone();
        shifted.issued_unix = 99;
        assert!(s.accept(&sign(shifted, &pair), 102, false).is_err());
        let v2 = sign(p, &pair);
        s.accept(&v2, 102, false).unwrap();
        drop(s);
        let s = Store::open(&dir.0).unwrap();
        assert!(s.render(102, true).is_err());
        assert!(s.accept(&v1, 102, false).is_err());
        s.accept(&v2, 102, false).unwrap();
        assert_eq!(s.render(102, false).unwrap()["active_members"], 0);
        fs::write(dir.0.join("members.json"), original).unwrap();
        assert!(s.render(102, true).is_err());
        s.render(102, false).unwrap();
        assert_eq!(fs::read(dir.0.join("members.json")).unwrap(), b"{}");
        assert!(s.render(120, false).is_err());
        fs::remove_file(s.path(2)).unwrap();
        assert!(s.latest().is_err());
        assert!(s.accept(&v1, 105, false).is_err());
    }
}
