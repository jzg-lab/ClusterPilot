//! The directory lock is held for local operations only, never across I/O
//! with a peer. A promise, vote or receipt cannot leave before fsync.
use super::*;
use ring::rand::SystemRandom;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    time::{Duration, Instant},
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Identity {
    pub network: String,
    pub root: String,
    pub public: String,
    pub node: Option<String>,
}

#[derive(Clone)]
pub(super) struct Local {
    pub id: String,
    pub public: String,
    pub secret: Vec<u8>,
}
impl Local {
    pub fn sign(&self, domain: &str, body: &impl Serialize) -> Result<String> {
        let pair = pair(&self.secret)?;
        if STANDARD.encode(pair.public_key()) != self.public {
            return Err(bad("local key mismatch"));
        }
        Ok(STANDARD.encode(pair.sign(&message(domain, body)?)))
    }
    pub fn registered(&self, p: &Plan) -> bool {
        p.get(&self.id).is_some_and(|d| d.public == self.public)
    }
}
fn pair(bytes: &[u8]) -> Result<Ed25519KeyPair> {
    Ed25519KeyPair::from_pkcs8(bytes).map_err(|_| bad("invalid local key"))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Head {
    pub version: u64,
    pub digest: String,
}
impl Head {
    pub fn of(p: &Plan) -> Result<Self> {
        Ok(Self {
            version: p.version,
            digest: p.digest()?,
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    pub who: String,
    pub incarnation: u64,
    pub stored: Head,
    pub at_unix: i64,
    pub signature: String,
}
impl Receipt {
    pub fn verify(&self, p: &Plan) -> Result<()> {
        let device = p.device(&self.who)?;
        if self.stored != Head::of(p)?
            || device.incarnation != self.incarnation
            || self.at_unix < p.issued_unix
        {
            return Err(bad("receipt does not match local decision"));
        }
        verify(
            &device.public,
            "stored",
            &(&self.who, self.incarnation, &self.stored, self.at_unix),
            &self.signature,
        )
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    pub head: Head,
    pub observed: i64,
    pub slot: Slot,
    pub receipts: BTreeMap<String, Receipt>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sealed {
    data: State,
    signature: String,
}
pub(super) struct Store {
    pub path: PathBuf,
    pub local: Local,
    pub trust: Identity,
    pub state: State,
    pub history: History,
    pub chain: Vec<Decision>,
    _lock: File,
}
fn private(path: &Path, dir: bool) -> Result<()> {
    let meta = path.symlink_metadata()?;
    if meta.permissions().mode() & 0o077 != 0
        || (if dir { !meta.is_dir() } else { !meta.is_file() })
    {
        return Err(bad("insecure network state"));
    }
    Ok(())
}

pub(super) fn create(dir: &Path, network: &str, member: Option<(&str, &str)>) -> Result<Value> {
    if !id(network) || member.is_some_and(|(who, _)| !id(who)) {
        return Err(bad("invalid network or device ID"));
    }
    let bytes =
        Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| bad("keygen failed"))?;
    let public = STANDARD.encode(pair(bytes.as_ref())?.public_key());
    let root = match member {
        Some((_, root)) => STANDARD.encode(key(root)?),
        None => public.clone(),
    };
    let node = member.map(|(who, _)| who.to_string());
    let trust = Identity {
        network: network.to_string(),
        root,
        public: public.clone(),
        node,
    };
    let local = Local {
        id: trust.node.clone().unwrap_or_default(),
        public,
        secret: bytes.as_ref().to_vec(),
    };
    fs::DirBuilder::new().mode(0o700).create(dir)?;
    put(&dir.join("network.pk8"), &local.secret)?;
    write_json(&dir.join("identity.json"), &trust)?;
    let data = State::default();
    let signature = local.sign("local", &(&trust, &data))?;
    write_json(&dir.join("state.json"), &Sealed { data, signature })?;
    Ok(json!(trust))
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        private(dir, true)?;
        let lock = File::open(dir)?;
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5))
                }
                Err(e) => return Err(e.into()),
            }
        }
        for f in ["network.pk8", "identity.json", "state.json"] {
            private(&dir.join(f), false)?;
        }
        let trust: Identity = decode(&dir.join("identity.json"))?;
        let local = Local {
            id: trust.node.clone().unwrap_or_default(),
            public: trust.public.clone(),
            secret: read(&dir.join("network.pk8"))?,
        };
        if STANDARD.encode(pair(&local.secret)?.public_key()) != trust.public
            || (trust.node.is_none() != (trust.root == trust.public))
        {
            return Err(bad("wrong network identity"));
        }
        let sealed: Sealed = decode(&dir.join("state.json"))?;
        verify(
            &trust.public,
            "local",
            &(&trust, &sealed.data),
            &sealed.signature,
        )?;
        let mut s = Self {
            path: dir.to_owned(),
            local,
            trust,
            state: sealed.data,
            history: History::default(),
            chain: Vec::new(),
            _lock: lock,
        };
        let now = crate::now();
        if s.state.observed > now || now <= 0 {
            return Err(bad("network clock moved backwards"));
        }
        // Verify each link including changes to the manager set. Never trust a
        // new set to authorize itself or jump from genesis to the latest file.
        for n in 1..=s.state.head.version {
            let item = s.load(n)?;
            s.verify_next(&item)?;
            s.history.remember(item.plan());
            s.chain.push(item);
        }
        if s.current().map(Head::of).transpose()?.unwrap_or_default() != s.state.head {
            return Err(bad("incomplete or conflicting durable network state"));
        }
        // A crash between publishing the decision and updating the state
        // floor must finish the same decision before new votes can be sent.
        let mut highest = s.state.head.version;
        for entry in fs::read_dir(dir)? {
            let name = entry?.file_name();
            if let Some(n) = name.to_string_lossy().strip_suffix(".decision") {
                let index = n
                    .parse::<u64>()
                    .map_err(|_| bad("invalid history filename"))?;
                if index == 0 || format!("{index:020}") != n {
                    return Err(bad("unexpected history filename"));
                }
                highest = highest.max(index);
            }
        }
        if highest > s.state.head.version {
            // Validate every record before exposing any recovered projection.
            for n in s.state.head.version + 1..=highest {
                let item = s.load(n)?;
                s.verify_next(&item)?;
                s.history.remember(item.plan());
                s.chain.push(item);
            }
            s.activate()?;
        }
        if s.state.observed < now {
            let prior = s.state.observed;
            s.state.observed = now;
            // Do not rewrite all receipts for every idle listener tick. A
            // transition past ANY expiry is always durable before returning.
            // Every write of a vote, receipt or decision also records time.
            let crossed = |at| prior < at && at <= now;
            if now - prior >= 60
                || s.current().is_some_and(|p| {
                    crossed(p.expires_unix)
                        || p.devices
                            .iter()
                            .filter_map(|d| d.credential.as_ref())
                            .any(|m| crossed(m.expiry_unix))
                })
            {
                s.flush()?;
            }
        }
        Ok(s)
    }
    fn record(&self, n: u64) -> PathBuf {
        self.path.join(format!("{n:020}.decision"))
    }
    fn load(&self, n: u64) -> Result<Decision> {
        let path = self.record(n);
        private(&path, false)?;
        decode(&path)
    }
    pub fn current(&self) -> Option<&Plan> {
        self.chain.last().map(Decision::plan)
    }
    pub fn plan(&self) -> Result<&Plan> {
        self.current()
            .ok_or_else(|| bad("no installed network decision"))
    }
    pub fn participant(&self) -> Result<&Plan> {
        let p = self.plan()?;
        if !self.local.registered(p) {
            return Err(bad("local identity is not enrolled"));
        }
        Ok(p)
    }
    pub fn flush(&self) -> Result<()> {
        let sig = self.local.sign("local", &(&self.trust, &self.state))?;
        write_json(
            &self.path.join("state.json"),
            &json!({"data":self.state,"signature":sig}),
        )
    }
    pub fn verify_next(&self, next: &Decision) -> Result<()> {
        next.check(self.current(), &self.trust, &self.history)?;
        if next.plan().issued_unix > crate::now() {
            return Err(bad("future network decision"));
        }
        Ok(())
    }
    fn activate(&mut self) -> Result<()> {
        self.state = State {
            head: Head::of(self.plan()?)?,
            observed: crate::now(),
            ..State::default()
        };
        // The certificate is already durable. Persist the floor last, so
        // a crash before projection will finish it on the next open.
        self.project(false)?;
        self.flush()
    }
    fn append_verified(&mut self, next: Decision) -> Result<()> {
        let path = self.record(next.plan().version);
        if path.try_exists()? {
            return Err(bad("unexpected existing network version"));
        }
        write_json(&path, &next)?;
        self.history.remember(next.plan());
        self.chain.push(next);
        Ok(())
    }
    pub fn install_verified(&mut self, input: Vec<Decision>) -> Result<()> {
        let current = self.chain.len();
        for d in input.into_iter().skip(current) {
            self.append_verified(d)?;
        }
        if current < self.chain.len() {
            self.activate()?;
        }
        Ok(())
    }
    pub fn commit(&mut self, next: Decision) -> Result<()> {
        if let Some(p) = self.current()
            && p == next.plan()
        {
            // Validate duplicate envelopes too. A matching public hash alone
            // is not a certificate and must not elicit a positive receipt.
            let mut h = History::default();
            let prefix = &self.chain[..self.chain.len() - 1];
            for v in prefix {
                h.remember(v.plan());
            }
            next.check(prefix.last().map(Decision::plan), &self.trust, &h)?;
            self.project(false)?;
            return Ok(());
        }
        self.verify_next(&next)?;
        self.append_verified(next)?;
        self.activate()
    }
    pub fn receipt(&self) -> Result<Receipt> {
        let p = self.participant()?;
        let who = self.local.id.clone();
        let incarnation = p.device(&who)?.incarnation;
        let stored = self.state.head.clone();
        let at_unix = crate::now();
        let signature = self
            .local
            .sign("stored", &(&who, incarnation, &stored, at_unix))?;
        Ok(Receipt {
            who,
            incarnation,
            stored,
            at_unix,
            signature,
        })
    }
    pub fn note(&mut self, r: Receipt) -> Result<()> {
        r.verify(self.plan()?)?;
        if r.at_unix > crate::now() + 5 {
            return Err(bad("future receipt"));
        }
        if !self.state.receipts.contains_key(&r.who) {
            self.state.receipts.insert(r.who.clone(), r);
            self.flush()?;
        }
        Ok(())
    }

    // Only the current, designated publisher gets a projection. Removing its
    // role clears the file. It cannot revoke an already running ET instance.
    pub fn project(&self, check_only: bool) -> Result<usize> {
        let p = self.plan()?;
        let now = crate::now();
        let path = self.path.join("members.json");
        let eligible =
            self.local.registered(p) && p.publisher(&self.local.id) && p.live(now).is_ok();
        let policy = p.policy();
        let map = if eligible {
            policy.projection(now)
        } else {
            BTreeMap::new()
        };
        let raw = serde_json::to_vec(&map)?;
        if check_only {
            if !eligible || read(&path)? != raw {
                return Err(bad("publisher not current or projection differs"));
            }
        } else if eligible || path.try_exists()? {
            put(&path, &raw)?;
        }
        Ok(map.len())
    }
    pub fn status(&self) -> Result<Value> {
        let p = self.plan()?;
        let mut saved = Vec::new();
        let mut pending = Vec::new();
        for d in &p.devices {
            if (self.local.public == d.public && self.local.id == d.id)
                || self
                    .state
                    .receipts
                    .get(&d.id)
                    .is_some_and(|r| r.verify(p).is_ok())
            {
                saved.push(&d.id);
            } else {
                pending.push(&d.id);
            }
        }
        let n = p.managers.len() / 2 + 1;
        let mut domains = BTreeMap::new();
        for id in &p.managers {
            *domains
                .entry(p.device(id)?.domain.as_str())
                .or_insert(0usize) += 1;
        }
        let now = crate::now();
        let expired: Vec<_> = p
            .devices
            .iter()
            .filter(|d| d.credential.as_ref().is_some_and(|m| m.expiry_unix <= now))
            .map(|d| &d.id)
            .collect();
        Ok(
            json!({"network":p.network,"head":self.state.head,"device":self.trust.node,
            "enrolled":self.local.registered(p),"managers":p.managers,"required":n,
            "survives_one_manager_domain_loss":domains.values().all(|count|p.managers.len()-count>=n),
            "publishers":p.publishers,"saved":saved,"pending":pending,
            "expires_unix":p.expires_unix,"publication_valid":p.live(now).is_ok(),
            "expired_credentials":expired,
            "accepted_pending": self.state.slot.accepted.is_some(),
            "runtime_verified":false,"revocation_proven":false}),
        )
    }
}
