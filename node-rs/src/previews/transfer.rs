//! Paired, opt-in transfer of a version-pinned preview service. Only the
//! private operator socket may request a decision. No HTTP control route.
//! A reservation cannot release itself on a timeout: the other end may have
//! durably retired before an acknowledgement was lost.
use super::{
    Jobs, MAX_JOBS, Receipt, Service,
    handoff::{private_dir, regular},
    hex_digest, invalid, inventory, lower_hex, millis,
};
use crate::{Caller, valid_id};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{
    rand::SystemRandom,
    signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

mod copies;
mod journal;
mod local;
pub(crate) use local::control;
pub(super) use local::serve;

const MARKER: &str = ".handoff";
const FRESH: i64 = 30_000;
const MAX_RECORD: u64 = 8192;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    directory: PathBuf,
    from: String,
    to: String,
    peer_public: String,
    reviewer: String,
    review_agent: String,
}

impl Config {
    // A verified handoff must leave a reader for the original receipts.
    // A later policy change must also reach the next inventory report.
    pub(super) fn reviewer_authorized(&self, svc: &Service, through: i64) -> bool {
        svc.identities.iter().any(|id| {
            let c = &id.caller;
            c.source == self.reviewer
                && c.agent == self.review_agent
                && c.preview_read
                && c.expires_unix.is_none_or(|end| end > through)
        })
    }
}

pub(super) struct Link {
    origin: bool,
    peer: Vec<u8>,
    key: Ed25519KeyPair,
    scope: String,
    root: PathBuf,
    spool: PathBuf,
    _lock: File,
}

type Index = BTreeMap<String, String>;
#[derive(Debug, Default, Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Stage {
    #[default]
    Open,
    Draining,
    Offered,
    Staged,
    Reserved,
    Cancelled,
    Released,
    Retired,
    Active,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Statement {
    stage: Stage,
    generation: u64,
    change: String,
    scope: String,
    receipts: Index,
    at_ms: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    statement: Statement,
    signature: String,
}

fn require(ok: bool) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(invalid("incomplete or conflicting preview transfer"))
    }
}
fn message(s: &Statement) -> io::Result<Vec<u8>> {
    let mut b = b"clusterpilot preview transfer v1\0".to_vec();
    serde_json::to_writer(&mut b, s)?;
    Ok(b)
}
impl Proof {
    fn sign(s: Statement, key: &Ed25519KeyPair) -> io::Result<Self> {
        let signature = STANDARD.encode(key.sign(&message(&s)?).as_ref());
        Ok(Self {
            statement: s,
            signature,
        })
    }
    fn verify(&self, key: &[u8]) -> io::Result<()> {
        let signature = STANDARD
            .decode(&self.signature)
            .map_err(|_| invalid("invalid transfer signature"))?;
        UnparsedPublicKey::new(&ED25519, key)
            .verify(&message(&self.statement)?, &signature)
            .map_err(|_| invalid("transfer signature mismatch"))
    }
}

fn create(path: &Path, raw: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(raw)?;
    f.sync_all()
}

pub(crate) fn initialize(directory: &Path, spool: &Path) -> io::Result<()> {
    private_dir(spool)?;
    let lock = File::open(spool)?;
    lock.try_lock().map_err(io::Error::from)?;
    require(!spool.join(MARKER).try_exists()? && !spool.join(".drain").try_exists()?)?;
    fs::DirBuilder::new().mode(0o700).create(directory)?;
    let a = spool.canonicalize()?;
    let b = directory.canonicalize()?;
    require(!b.starts_with(&a) && !a.starts_with(&b))?;
    let rng = SystemRandom::new();
    let doc = Ed25519KeyPair::generate_pkcs8(&rng)
        .map_err(|_| invalid("transfer identity unavailable"))?;
    let key =
        Ed25519KeyPair::from_pkcs8(doc.as_ref()).map_err(|_| invalid("transfer key error"))?;
    let public = STANDARD.encode(key.public_key().as_ref());
    create(&directory.join("identity.pk8"), doc.as_ref())?;
    journal::first(&key, directory, spool)?;
    lock.sync_all()?;
    println!("{public}");
    Ok(())
}

impl Link {
    pub(super) fn open(config: &super::Config, node: &str) -> io::Result<Option<Self>> {
        let marker = config.spool.join(MARKER);
        let Some(c) = &config.transfer else {
            require(
                matches!(fs::symlink_metadata(marker),Err(e) if e.kind()==io::ErrorKind::NotFound),
            )?;
            return Ok(None);
        };
        let inv = config
            .inventory
            .as_ref()
            .ok_or_else(|| invalid("managed transfer needs inventory"))?;
        let archive = inv
            .archive
            .as_ref()
            .ok_or_else(|| invalid("managed transfer needs a private archive"))?;
        private_dir(&c.directory)?;
        let root = c.directory.canonicalize()?;
        for dir in [&config.spool, &inv.directory, archive] {
            let p = dir.canonicalize()?;
            require(!p.starts_with(&root) && !root.starts_with(&p))?;
        }
        require(
            !config.spool.join(".drain").try_exists()?
                && c.from != c.to
                && [&c.from, &c.to, &c.reviewer, &c.review_agent]
                    .into_iter()
                    .all(|s| valid_id(s)),
        )?;
        let lock = File::open(&root)?;
        lock.try_lock().map_err(io::Error::from)?;
        let key_file = root.join("identity.pk8");
        require(fs::symlink_metadata(&key_file)?.permissions().mode() & 0o077 == 0)?;
        let key = Ed25519KeyPair::from_pkcs8(&regular(&key_file, 1024)?)
            .map_err(|_| invalid("invalid transfer key"))?;
        let peer = STANDARD
            .decode(&c.peer_public)
            .map_err(|_| invalid("invalid peer pin"))?;
        let public = STANDARD.encode(key.public_key().as_ref());
        require(
            peer.len() == 32
                && peer != [0; 32]
                && peer != key.public_key().as_ref()
                && STANDARD.encode(&peer) == c.peer_public,
        )?;
        // Both parties compute the same scope from their independent local policy.
        let origin = node == c.from;
        require(origin || node == c.to)?;
        let pair = if origin {
            (&public, &c.peer_public)
        } else {
            (&c.peer_public, &public)
        };
        let scope = hex_digest(&serde_json::to_vec(&(
            "preview-v1",
            &c.from,
            &c.to,
            pair,
            &config.sha256,
            &inv.catalog,
            &inv.source,
            &inv.agent,
            &c.reviewer,
            &c.review_agent,
        ))?);
        let link = Self {
            origin,
            peer,
            key,
            scope,
            root,
            spool: config.spool.clone(),
            _lock: lock,
        };
        link.verify_history()?;
        Ok(Some(link))
    }
}

pub(super) fn current(jobs: &Jobs) -> io::Result<Statement> {
    match &jobs.link {
        Some(link) => Ok(link.load()?.1),
        None => Ok(Statement::default()),
    }
}
impl Statement {
    pub(super) fn frozen(&self) -> bool {
        matches!(
            self.stage,
            Stage::Draining | Stage::Reserved | Stage::Retired
        )
    }
    pub(super) fn activated(&self) -> bool {
        self.stage == Stage::Active
    }
    pub(super) fn retired(&self) -> bool {
        self.stage == Stage::Retired
    }
    pub(super) fn standby_for_binding(&self, jobs: &Jobs) -> bool {
        jobs.link
            .as_ref()
            .is_some_and(|link| !link.origin && self.stage != Stage::Active)
    }
    pub(super) fn held(&self, jobs: &Jobs, caller: &Caller) -> bool {
        self.standby_for_binding(jobs)
            && jobs
                .config
                .inventory
                .as_ref()
                .is_some_and(|i| i.source == caller.source && i.agent == caller.agent)
    }
    pub(super) fn readable(&self, jobs: &Jobs, id: &str, c: &Caller) -> bool {
        self.stage != Stage::Active
            || !self.receipts.contains_key(id)
            || jobs
                .config
                .transfer
                .as_ref()
                .is_some_and(|cfg| c.source == cfg.reviewer && c.agent == cfg.review_agent)
    }
    // Imported IDs are terminal. A missing file must never turn an old POST
    // into a new job, even after a restart or a lost activation acknowledgement.
    pub(super) fn archive<'a>(
        &self,
        jobs: &'a Jobs,
        id: &str,
    ) -> io::Result<Option<(Receipt, &'a PathBuf)>> {
        if self.stage != Stage::Active {
            return Ok(None);
        }
        let Some(hash) = self.receipts.get(id) else {
            return Ok(None);
        };
        let dir = archive_dir(jobs)?;
        let raw = regular(&dir.join(format!("{id}.json")), 8192)?;
        let receipt: Receipt = serde_json::from_slice(&raw)?;
        require(receipt.task_id == id && &hex_digest(&serde_json::to_vec(&receipt)?) == hash)?;
        Ok(Some((receipt, dir)))
    }
}

fn archive_dir(jobs: &Jobs) -> io::Result<&PathBuf> {
    jobs.config
        .inventory
        .as_ref()
        .and_then(|c| c.archive.as_ref())
        .ok_or_else(|| invalid("missing archive"))
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Status {},
    Refresh { generation: u64, change: String },
    Drain { generation: u64, change: String },
    Offer { generation: u64, change: String },
    Cancel { generation: u64, change: String },
    Reserve { proof: Proof },
    Release { proof: Proof },
    Retire { proof: Proof },
    Activate { proof: Proof },
}

impl Link {
    fn check_peer(&self, p: Proof, expected: Stage, now: i64) -> io::Result<Statement> {
        p.verify(&self.peer)?;
        let s = p.statement;
        require(
            s.scope == self.scope
                && s.stage == expected
                && s.generation > 0
                && lower_hex(&s.change, 32)
                && s.receipts.len() <= MAX_JOBS
                && s.receipts
                    .iter()
                    .all(|(id, d)| lower_hex(id, 32) && lower_hex(d, 64))
                && s.at_ms <= now + 1000
                && s.at_ms > now - FRESH,
        )?;
        Ok(s)
    }

    fn standby(&self, svc: &Service, jobs: &Jobs, receipts: &Index) -> io::Result<()> {
        let cfg = jobs
            .config
            .transfer
            .as_ref()
            .ok_or_else(|| invalid("transfer config"))?;
        let inv = jobs
            .config
            .inventory
            .as_ref()
            .ok_or_else(|| invalid("transfer inventory"))?;
        let now = millis() / 1000;
        let submitter = svc.identities.iter().any(|id| {
            let c = &id.caller;
            c.source == inv.source
                && c.agent == inv.agent
                && c.preview_submit
                && c.expires_unix.is_none_or(|end| end > now + 60)
        });
        require(!self.origin && submitter && cfg.reviewer_authorized(svc, now + 60))?;
        let spool = inventory::settled(&jobs.config.spool, false)?;
        let copies = inventory::settled(archive_dir(jobs)?, true)?;
        require(
            spool.len() < MAX_JOBS
                && jobs.space_available()?
                && &copies == receipts
                && receipts.keys().all(|id| !spool.contains_key(id))
                && !jobs.config.spool.join(".drain").try_exists()?,
        )
    }

    fn execute(&self, svc: &Service, jobs: &Jobs, request: Request) -> io::Result<Proof> {
        let _guard = jobs.access.lock().map_err(|_| invalid("preview lock"))?;
        let (position, last) = self.load()?;
        let now = millis();
        let same = |gen_id: u64, id: &str| gen_id == last.generation && id == last.change;
        let mut next = last.clone();
        next.scope = self.scope.clone();
        next.at_ms = now;
        let mut persist = true;
        match request {
            Request::Status {} => {
                // A fresh reservation must always be earned by re-reading both
                // inventories. A status lookup only returns the original attestation.
                return Proof::sign(last, &self.key);
            }
            Request::Refresh { generation, change } => {
                require(same(generation, &change))?;
                match last.stage {
                    Stage::Reserved => self.standby(svc, jobs, &last.receipts)?,
                    Stage::Retired | Stage::Cancelled if self.origin => (),
                    _ => return Err(invalid("no recoverable decision")),
                }
                persist = false;
            }
            Request::Drain { generation, change } => {
                require(self.origin && lower_hex(&change, 32))?;
                if last.stage == Stage::Draining && same(generation, &change) {
                    return Proof::sign(last, &self.key);
                }
                require(
                    matches!(last.stage, Stage::Open | Stage::Cancelled)
                        && position < journal::LAST - 1
                        && last.generation.checked_add(1) == Some(generation)
                        && change != last.change,
                )?;
                next.stage = Stage::Draining;
                next.change = change;
                next.generation = generation;
            }
            Request::Offer { generation, change } => {
                require(self.origin && same(generation, &change) && last.stage == Stage::Draining)?;
                next.stage = Stage::Offered;
                next.receipts = inventory::settled(&jobs.config.spool, false)?;
                persist = false;
            }
            Request::Cancel { generation, change } => {
                require(
                    self.origin
                        && same(generation, &change)
                        && matches!(last.stage, Stage::Draining | Stage::Cancelled),
                )?;
                next.stage = Stage::Cancelled;
                persist = last.stage != Stage::Cancelled;
            }
            Request::Reserve { proof } => {
                let offer = self.check_peer(proof, Stage::Offered, now)?;
                require(!self.origin)?;
                if last.stage == Stage::Reserved && same(offer.generation, &offer.change) {
                    require(offer.receipts == last.receipts)?;
                    persist = false;
                } else {
                    // A newer offer from the same pinned origin can only be
                    // issued after cancellation. It also settles a lost release.
                    require(
                        matches!(last.stage, Stage::Open | Stage::Released | Stage::Reserved)
                            && position < journal::LAST - 1
                            && offer.generation > last.generation,
                    )?;
                }
                self.standby(svc, jobs, &offer.receipts)?;
                next = Statement {
                    stage: Stage::Reserved,
                    at_ms: now,
                    ..offer
                };
            }
            Request::Release { proof } => {
                let cancelled = self.check_peer(proof, Stage::Cancelled, now)?;
                require(
                    !self.origin
                        && cancelled.receipts.is_empty()
                        && (matches!(last.stage, Stage::Open | Stage::Released | Stage::Reserved)
                            && cancelled.generation > last.generation
                            || matches!(last.stage, Stage::Reserved | Stage::Released)
                                && same(cancelled.generation, &cancelled.change)),
                )?;
                next = Statement {
                    stage: Stage::Released,
                    at_ms: now,
                    ..cancelled
                };
                persist = last.generation != next.generation || last.stage != Stage::Released;
            }
            Request::Retire { proof } => {
                let hold = self.check_peer(proof, Stage::Reserved, now)?;
                require(
                    self.origin
                        && same(hold.generation, &hold.change)
                        && matches!(last.stage, Stage::Draining | Stage::Retired),
                )?;
                require(hold.receipts == inventory::settled(&jobs.config.spool, false)?)?;
                if last.stage == Stage::Retired {
                    require(last.receipts == hold.receipts)?;
                    persist = false;
                }
                next.stage = Stage::Retired;
                next.receipts = hold.receipts;
            }
            Request::Activate { proof } => {
                let sealed = self.check_peer(proof, Stage::Retired, now)?;
                require(
                    !self.origin
                        && same(sealed.generation, &sealed.change)
                        && matches!(last.stage, Stage::Reserved | Stage::Active)
                        && last.receipts == sealed.receipts,
                )?;
                if last.stage == Stage::Active {
                    return Proof::sign(last, &self.key);
                }
                self.standby(svc, jobs, &sealed.receipts)?;
                next.stage = Stage::Active;
            }
        }
        require((now..now + 5000).contains(&millis()))?;
        if persist {
            self.append(position, next)
        } else {
            Proof::sign(next, &self.key)
        }
    }
}

#[derive(Serialize)]
pub(super) struct Progress<'a> {
    from: &'a str,
    to: &'a str,
    stage: Stage,
    generation: u64,
    change: &'a str,
    scope: &'a str,
    manifest: String,
}

impl Statement {
    pub(super) fn progress<'a>(&'a self, jobs: &'a Jobs) -> io::Result<Option<Progress<'a>>> {
        let Some(cfg) = &jobs.config.transfer else {
            return Ok(None);
        };
        match self.stage {
            Stage::Retired => {
                require(inventory::settled(&jobs.config.spool, false)? == self.receipts)?
            }
            Stage::Reserved | Stage::Active => {
                require(inventory::settled(archive_dir(jobs)?, true)? == self.receipts)?
            }
            Stage::Draining => (),
            _ => return Ok(None),
        }
        Ok(Some(Progress {
            from: &cfg.from,
            to: &cfg.to,
            stage: self.stage,
            generation: self.generation,
            change: &self.change,
            scope: &self.scope,
            manifest: hex_digest(&serde_json::to_vec(&self.receipts)?),
        }))
    }
}
