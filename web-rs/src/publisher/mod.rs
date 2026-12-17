//! Standby publisher. Keychain is used only by the installed macOS binary.
//! No fallback to files for its role, local secret, or signing identity.
use crate::{
    gateway::{atomic, random, read, sha},
    links::{client, post},
    mesh::{
        admission::{Assignment, PREFIX, Publication, PublicationReport, Reply, keys},
        *,
    },
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::time::{Instant, sleep, timeout};
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};
use zeroize::{Zeroize, Zeroizing};
#[cfg(target_os = "macos")]
mod lifecycle;
mod runtime;
const LOCAL: &str = "clusterpilot/publisher/local/v1\0";
const REGISTRATION: &str = "registration-v1";
const ROLE: &str = "admission-v1";
const TEST: &str = "health-test-v1";
#[cfg(target_os = "macos")]
mod vault {
    use super::*;
    use security_framework::{
        os::macos::keychain::SecKeychain,
        passwords::{delete_generic_password, get_generic_password},
    };
    const NAME: &str = "org.clusterpilot.publisher";
    pub fn add(account: &str, raw: &[u8]) -> io::Result<()> {
        if raw.is_empty() || raw.len() > 8192 {
            return Err(bad());
        }
        let _lock = SecKeychain::disable_user_interaction().map_err(|_| bad())?;
        SecKeychain::default()
            .and_then(|k| k.add_generic_password(NAME, account, raw))
            .map_err(|_| bad())
    }
    pub fn get(account: &str) -> io::Result<Zeroizing<Vec<u8>>> {
        let _lock = SecKeychain::disable_user_interaction().map_err(|_| bad())?;
        let v = Zeroizing::new(get_generic_password(NAME, account).map_err(|_| bad())?);
        if v.is_empty() || v.len() > 8192 {
            return Err(bad());
        }
        Ok(v)
    }
    pub fn remove(account: &str) -> io::Result<()> {
        if account != ROLE && account != TEST {
            return Err(bad());
        }
        let _lock = SecKeychain::disable_user_interaction().map_err(|_| bad())?;
        match delete_generic_password(NAME, account) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == -25300 => Ok(()),
            _ => Err(bad()),
        }
    }
}
#[cfg(not(target_os = "macos"))]
mod vault {
    use super::*;
    pub fn add(_: &str, _: &[u8]) -> io::Result<()> {
        Err(bad())
    }
    pub fn get(_: &str) -> io::Result<Zeroizing<Vec<u8>>> {
        Err(bad())
    }
    pub fn remove(_: &str) -> io::Result<()> {
        Err(bad())
    }
}
struct Identity {
    code: String,
    id: String,
    key: Ed25519KeyPair,
    receiver: Zeroizing<[u8; 32]>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Role {
    assignment: Assignment,
    local: String,
}
impl Drop for Role {
    fn drop(&mut self) {
        self.local.zeroize()
    }
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Decision {
    id: String,
    revision: u64,
    action: String,
    generation: u64,
    hash: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signed {
    decision: Decision,
    signature: String,
}
impl Decision {
    fn save(&self, dir: &Path, key: &Ed25519KeyPair) -> io::Result<()> {
        let record = Signed {
            decision: self.clone(),
            signature: STANDARD.encode(key.sign(&message(LOCAL, self)?)),
        };
        atomic(&dir.join("decision.json"), &encode(&record)?)
    }
    fn next(&self, v: &Reply, a: &Assignment, t: i64) -> io::Result<Self> {
        if self.id != v.id
            || v.revision < self.revision
            || v.revision > MAX
            || self.action == "retired"
            || v.action != "enabled" && !v.publication.is_empty()
        {
            return Err(bad());
        }
        let mut next = self.clone();
        next.revision = v.revision;
        next.action.clone_from(&v.action);
        match v.action.as_str() {
            "paused" | "retired" => {
                if v.revision == self.revision && v.action != self.action {
                    return Err(bad());
                }
            }
            "enabled" | "blocked" => {
                if self.action == "paused" && self.revision == v.revision {
                    return Err(bad());
                }
                if v.action == "enabled" {
                    let raw = STANDARD.decode(&v.publication).map_err(|_| bad())?;
                    let p = Publication::parse(&raw)?;
                    if p.policy.network != a.network || a.id != self.id || !p.valid(&a.pin, t) {
                        return Err(bad());
                    }
                    next.generation = p.policy.version;
                    next.hash = hex(&sha(&raw));
                    if next.generation < self.generation
                        || next.generation == self.generation
                            && (self.hash != next.hash || self.action == "blocked")
                    {
                        return Err(bad());
                    }
                }
            }
            _ => return Err(bad()),
        }
        Ok(next)
    }
    fn report(&self, state: &str) -> PublicationReport {
        let live = matches!(state, "running" | "disconnected");
        PublicationReport {
            id: self.id.clone(),
            boot: String::new(),
            at_ms: now(),
            revision: self.revision,
            state: state.into(),
            generation: if live { self.generation } else { 0 },
            digest: if live {
                self.hash.clone()
            } else {
                String::new()
            },
        }
    }
}
impl Identity {
    fn new(seed: &[u8]) -> io::Result<Self> {
        if seed.len() != 64 {
            return Err(bad());
        }
        let key = Ed25519KeyPair::from_seed_unchecked(&seed[..32]).map_err(|_| bad())?;
        let receiver = Zeroizing::new(seed[32..].try_into().unwrap());
        let combined = [
            key.public_key().as_ref(),
            &x25519(*receiver, X25519_BASEPOINT_BYTES),
        ]
        .concat();
        let code = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(combined));
        let id = keys(&code)?.id;
        Ok(Self {
            code,
            id,
            key,
            receiver,
        })
    }
    fn load(&self, dir: &Path) -> io::Result<Decision> {
        let s: Signed = file(&dir.join("decision.json"), 8192, true)?;
        let d = s.decision;
        if d.id != self.id
            || !(3..=MAX).contains(&d.revision)
            || !verify(
                &STANDARD.encode(self.key.public_key()),
                &s.signature,
                &message(LOCAL, &d)?,
            )
            || !matches!(
                d.action.as_str(),
                "pending" | "retired" | "blocked" | "paused" | "enabled"
            )
            || d.action == "enabled" && (d.generation == 0 || !check_hex(&d.hash, 64))
        {
            return Err(bad());
        }
        Ok(d)
    }
    fn import(&self, dir: &Path) -> io::Result<()> {
        if !matches!(dir.join("decision.json").symlink_metadata(),Err(e) if e.kind()==io::ErrorKind::NotFound)
        {
            return Err(bad());
        }
        let mut raw = vec![];
        io::stdin().take(2049).read_to_end(&mut raw)?;
        let assignment = Assignment::open(&raw, *self.receiver, &self.code, now() / 1000)?;
        let d = Decision {
            id: self.id.clone(),
            revision: assignment.revision,
            action: "pending".into(),
            generation: 0,
            hash: String::new(),
        };
        let role = Role {
            assignment,
            local: STANDARD.encode(random::<32>()?),
        };
        let encoded = Zeroizing::new(encode(&role)?);
        vault::add(ROLE, &encoded)?;
        if !vault::get(ROLE).is_ok_and(|t| t == encoded) || d.save(dir, &self.key).is_err() {
            vault::remove(ROLE)?;
            return Err(bad());
        }
        Ok(())
    }
    async fn exchange(&self, mut r: PublicationReport) -> io::Result<Reply> {
        let client = client()
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| bad())?;
        r.boot = post(&client, "/links/v1/challenge", &serde_json::json!({}), 1024).await?;
        if r.boot.len() != 24 {
            return Err(bad());
        }
        post(
            &client,
            "/links/v1/publisher",
            &Packet::sign(r, PUBLISHER, &self.key)?,
            8192,
        )
        .await
    }
    async fn serve(self, dir: PathBuf) -> io::Result<()> {
        let mut d = self.load(&dir)?;
        let mut runner = if d.action == "retired" {
            vault::remove(ROLE)?;
            None
        } else {
            let role: Role = decode(&vault::get(ROLE)?, 8192)?;
            if !role.assignment.valid(&self.id)
                || role.assignment.revision > d.revision
                || !STANDARD.decode(&role.local).is_ok_and(|b| b.len() == 32)
            {
                return Err(bad());
            }
            Some(runtime::Runner::new(dir.clone(), role))
        };
        let id = Arc::new(self);
        let path = dir.join("status.json");
        let _cleanup = Cleanup(path.clone());
        let mut next_sync = Instant::now();
        let mut next_start = next_sync;
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        let mut busy = false;
        loop {
            if id.load(&dir)? != d {
                return Err(bad());
            }
            if let Some(r) = &mut runner
                && r.running()
                && (!r.alive() || !r.guard(&d).await)
            {
                r.stop().await;
                next_start = Instant::now() + Duration::from_secs(4);
                next_sync = Instant::now()
            }
            if !busy && Instant::now() >= next_sync {
                let state = match d.action.as_str() {
                    "pending" => "pending",
                    "enabled" => {
                        let r = runner.as_mut().ok_or_else(bad)?;
                        if !r.running()
                            && Instant::now() >= next_start
                            && r.start(&d).await.is_err()
                        {
                            next_start = Instant::now() + Duration::from_secs(5)
                        }
                        let status = r.health(&d).await;
                        if status == "fault" {
                            r.stop().await
                        }
                        status
                    }
                    _ => "stopped",
                };
                let report = d.report(state);
                atomic(&path, &encode(&report)?)?;
                let sender = tx.clone();
                let device = id.clone();
                busy = true;
                tokio::spawn(async move {
                    let _ = sender.send(device.exchange(report).await).await;
                });
                next_sync = Instant::now()
                    + Duration::from_secs(if matches!(state, "fault" | "disconnected") {
                        4
                    } else {
                        10
                    });
            }
            tokio::select! {
            _=tokio::signal::ctrl_c()=>break,
            _=term.recv()=>break,
            _=sleep(Duration::from_secs(1))=>{},
            reply=rx.recv()=>{
            busy=false;
            let (Some(Ok(v)),Some(r))=(reply,&mut runner)else{continue};
            let Ok(next)=d.next(&v,&r.role.assignment,now()/1000)else{continue};
            if next==d{continue}
            r.stop().await;
            if next.action=="enabled"&&r.accept(&next,&STANDARD.decode(&v.publication).map_err(|_|bad())?).await.is_err(){continue}
            next.save(&dir,&id.key)?;
            if next.action=="retired"{vault::remove(ROLE)?;runner=None}
            d=next;next_sync=Instant::now();next_start=next_sync;
            }
            }
        }
        if let Some(r) = &mut runner {
            r.stop().await
        }
        Ok(())
    }
}
struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
pub(super) fn self_test() -> io::Result<()> {
    let raw = Zeroizing::new(random::<32>()?);
    vault::add(TEST, &raw[..])?;
    let matched = vault::get(TEST).is_ok_and(|saved| saved.as_slice() == &raw[..]);
    vault::remove(TEST)?;
    if matched { Ok(()) } else { Err(bad()) }
}

fn create_identity() -> io::Result<Identity> {
    let seed = Zeroizing::new(random::<64>()?);
    vault::add(REGISTRATION, &seed[..])?;
    Identity::new(&vault::get(REGISTRATION)?)
}

fn existing_identity() -> io::Result<Identity> {
    Identity::new(&vault::get(REGISTRATION)?)
}

fn publisher_lock(dir: &Path) -> io::Result<OpenOptionsLock> {
    let lock = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(dir.join("publisher.lock"))?;
    lock.try_lock().map_err(io::Error::from)?;
    Ok(OpenOptionsLock { _file: lock })
}

struct OpenOptionsLock {
    _file: std::fs::File,
}

fn inspect(dir: &Path, identity: &Identity) -> io::Result<String> {
    let decision = identity.load(dir)?;
    let report: PublicationReport = file(&dir.join("status.json"), 8192, true)?;
    if report.id != decision.id
        || report.revision != decision.revision
        || !(now() - 44999..=now() + 1000).contains(&report.at_ms)
    {
        return Err(bad());
    }
    Ok(format!(
        "publisher {} revision {} state {} generation {}",
        decision.action, decision.revision, report.state, report.generation
    ))
}

pub async fn run() -> io::Result<()> {
    if rustix::process::geteuid().is_root() || !cfg!(target_os = "macos") {
        return Err(bad());
    }
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [command] = args.as_slice() else {
        return Err(bad());
    };
    if command == "self-test" {
        return self_test();
    }
    #[cfg(target_os = "macos")]
    if matches!(
        command.as_str(),
        "prepare" | "public" | "import" | "activate" | "verify" | "rollback"
    ) {
        return lifecycle::run(command).await;
    }
    let dir = std::env::home_dir()
        .ok_or_else(bad)?
        .join("Library/Application Support/ClusterPilotNode/publisher");
    let meta = dir.symlink_metadata()?;
    if !dir.is_absolute()
        || !meta.is_dir()
        || meta.uid() != rustix::process::getuid().as_raw()
        || meta.mode() & 0o777 != 0o700
        || dir.canonicalize()? != dir
        || std::env::current_exe()? != dir.join("clusterpilot-publisher")
    {
        return Err(bad());
    }
    let identity = if command == "init" {
        create_identity()?
    } else {
        existing_identity()?
    };
    match command.as_str() {
        "init" | "public" => println!("{}", identity.code),
        "inspect" => println!("{}", inspect(&dir, &identity)?),
        "import" | "serve" => {
            let _lock = publisher_lock(&dir)?;
            if command == "import" {
                identity.import(&dir)?
            } else {
                identity.serve(dir).await?
            }
        }
        _ => return Err(bad()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clusterpilot_node::membership::{Member, Policy};
    use std::os::unix::fs::PermissionsExt;

    fn identity() -> Identity {
        Identity::new(&[17; 64]).unwrap()
    }

    fn assignment(id: &str, network: &str, pin: &str) -> Assignment {
        Assignment {
            relay: "127.0.0.1:27462".into(),
            id: id.into(),
            revision: 3,
            network: network.into(),
            authority: "A".repeat(32),
            pin: pin.into(),
            address: "10.24.0.224".into(),
            issued: now() / 1000 - 1,
        }
    }

    fn publication(network: &str, key: &Ed25519KeyPair, issued: i64, version: u64) -> Vec<u8> {
        let policy = Policy {
            network: network.into(),
            version,
            issued_unix: issued,
            expires_unix: issued + 3600,
            members: vec![Member {
                id: "member-1".into(),
                pubkey: STANDARD.encode([29; 32]),
                created_at_unix: issued - 5,
                expiry_unix: issued + 1800,
            }],
        };
        let signed = Publication {
            signature: STANDARD.encode(key.sign(&policy.message().unwrap())),
            policy,
        };
        encode(&signed).unwrap()
    }

    #[test]
    fn decision_rejects_stale_conflicting_and_post_retirement_updates() {
        let identity = identity();
        let network = "cp-lab-publisher";
        let signer = Ed25519KeyPair::from_seed_unchecked(&[31; 32]).unwrap();
        let pin = STANDARD.encode(signer.public_key());
        let assignment = assignment(&identity.id, network, &pin);
        assert!(assignment.valid(&identity.id));
        let t = now() / 1000;
        let raw = publication(network, &signer, t, 4);
        let initial = Decision {
            id: identity.id.clone(),
            revision: 3,
            action: "pending".into(),
            generation: 0,
            hash: String::new(),
        };
        let enabled = Reply {
            id: identity.id.clone(),
            revision: 4,
            action: "enabled".into(),
            publication: STANDARD.encode(&raw),
        };
        let current = initial.next(&enabled, &assignment, t).unwrap();
        assert_eq!(current.generation, 4);
        assert_eq!(current.hash, hex(&sha(&raw)));

        let stale = Reply {
            revision: 3,
            ..enabled.clone()
        };
        assert!(current.next(&stale, &assignment, t).is_err());

        let blocked = Reply {
            revision: 5,
            action: "blocked".into(),
            publication: String::new(),
            ..enabled.clone()
        };
        let blocked = current.next(&blocked, &assignment, t).unwrap();
        assert_eq!(blocked.generation, current.generation);
        assert!(blocked.next(&enabled, &assignment, t).is_err());

        let retired = Reply {
            revision: 6,
            action: "retired".into(),
            publication: String::new(),
            ..enabled
        };
        let retired = blocked.next(&retired, &assignment, t).unwrap();
        assert!(
            retired
                .next(&retired_reply(&identity.id, 7), &assignment, t)
                .is_err()
        );
    }

    fn retired_reply(id: &str, revision: u64) -> Reply {
        Reply {
            id: id.into(),
            revision,
            action: "retired".into(),
            publication: String::new(),
        }
    }

    #[test]
    fn signed_local_decision_is_bound_to_identity_and_fails_closed_on_tampering() {
        let identity = identity();
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let pending = Decision {
            id: identity.id.clone(),
            revision: 3,
            action: "pending".into(),
            generation: 0,
            hash: String::new(),
        };
        pending.save(dir.path(), &identity.key).unwrap();
        assert!(identity.load(dir.path()).unwrap() == pending);

        let other = Identity::new(&[19; 64]).unwrap();
        assert!(other.load(dir.path()).is_err());

        let mut raw = std::fs::read(dir.path().join("decision.json")).unwrap();
        let i = raw.iter().position(|b| *b == b'3').unwrap();
        raw[i] = b'4';
        std::fs::write(dir.path().join("decision.json"), raw).unwrap();
        assert!(identity.load(dir.path()).is_err());
    }
}
