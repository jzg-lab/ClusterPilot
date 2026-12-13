use super::{
    policy::{Binding, Publication, Roster, Route, Signed, WEEK},
    state_io::*,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::Path,
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub network: String,
    pub root: String,
    pub local: Option<String>,
    pub public: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Floor {
    version: u64,
    digest: String,
    observed_unix: i64,
}

pub struct Store<'a> {
    dir: &'a Path,
    pub identity: Identity,
    floor: Floor,
    pub current: Option<Signed>,
    _lock: File,
}

fn private(path: &Path, dir: bool) -> Result<()> {
    let meta = path.symlink_metadata()?;
    if meta.permissions().mode() & 0o077 != 0 || if dir { !meta.is_dir() } else { !meta.is_file() }
    {
        return Err(bad("insecure identity store"));
    }
    Ok(())
}
pub fn create(dir: &Path, network: &str, device: Option<(&str, &Path)>) -> Result<Value> {
    if !id(network) || device.is_some_and(|(name, _)| !id(name)) {
        return Err(bad("invalid name"));
    }
    let secret =
        Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| bad("keygen failed"))?;
    let pair = Ed25519KeyPair::from_pkcs8(secret.as_ref()).map_err(|_| bad("invalid key"))?;
    let public = STANDARD.encode(pair.public_key());
    let (root, local) = match device {
        None => (public.clone(), None),
        Some((name, path)) => {
            let s =
                String::from_utf8(read(path)?).map_err(|_| bad("expected authority public key"))?;
            let root = STANDARD.encode(key(s.trim())?);
            if root == public {
                return Err(bad("root must be separate"));
            }
            (root, Some(name.to_string()))
        }
    };
    fs::DirBuilder::new().mode(0o700).create(dir)?;
    let identity = Identity {
        network: network.to_string(),
        root,
        local,
        public,
    };
    put(&dir.join("private.pk8"), secret.as_ref())?;
    put(&dir.join("public.key"), identity.public.as_bytes())?;
    write_json(&dir.join("identity.json"), &identity)?;
    write_json(
        &dir.join("floor.json"),
        &Floor {
            version: 0,
            digest: String::new(),
            observed_unix: 0,
        },
    )?;
    Ok(json!({"stage":"created","authority":device.is_none()}))
}

impl<'a> Store<'a> {
    pub fn open(dir: &'a Path) -> Result<Self> {
        private(dir, true)?;
        let f = File::open(dir)?;
        // A stopped writer must not tie up the target's blocking workers.
        // Wait for short atomic updates, then fail this check closed.
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            match f.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => return Err(e.into()),
            }
        }
        for name in ["identity.json", "floor.json", "private.pk8"] {
            private(&dir.join(name), false)?
        }
        let identity: Identity = decode(&dir.join("identity.json"))?;
        key(&identity.root)?;
        key(&identity.public)?;
        if !id(&identity.network)
            || identity.local.as_ref().is_some_and(|s| !id(s))
            || identity.local.is_none() != (identity.public == identity.root)
        {
            return Err(bad("invalid identity"));
        }
        let floor: Floor = decode(&dir.join("floor.json"))?;
        let mut state = Self {
            dir,
            identity,
            floor,
            current: None,
            _lock: f,
        };
        let path = dir.join("current.signed");
        if path.try_exists()? {
            private(&path, false)?;
            let s: Signed = decode(&path)?;
            s.verify(&state.identity.root)?;
            let v = s.body.roster.version;
            let digest = s.body.digest()?;
            if s.body.roster.network != state.identity.network
                || v == 0
                || v < state.floor.version
                || (v == state.floor.version && digest != state.floor.digest)
            {
                return Err(bad("corrupt or older state"));
            }
            // A crash between the two atomic replacements must never allow a
            // previously revoked version to become current again.
            if v > state.floor.version {
                state.save_floor(v, digest)?
            }
            state.current = Some(s);
        } else if state.floor.version != 0 || !state.floor.digest.is_empty() {
            return Err(bad("missing signed state"));
        }
        Ok(state)
    }
    fn save_floor(&mut self, version: u64, digest: String) -> Result<()> {
        self.floor.version = version;
        self.floor.digest = digest;
        write_json(&self.dir.join("floor.json"), &self.floor)
    }
    fn clock(&mut self, now: i64) -> Result<()> {
        if self.floor.observed_unix < 0 || now <= 0 || now < self.floor.observed_unix {
            return Err(bad("clock rollback"));
        }
        if now > self.floor.observed_unix {
            self.floor.observed_unix = now;
            write_json(&self.dir.join("floor.json"), &self.floor)?;
        }
        Ok(())
    }
    pub fn secret(&self) -> Result<Vec<u8>> {
        let bytes = read(&self.dir.join("private.pk8"))?;
        let pair = Ed25519KeyPair::from_pkcs8(&bytes).map_err(|_| bad("invalid device key"))?;
        if STANDARD.encode(pair.public_key()) != self.identity.public {
            return Err(bad("wrong local key"));
        }
        Ok(bytes)
    }
    pub fn publish(&mut self, roster: Roster, now: i64) -> Result<Value> {
        if self.identity.local.is_some() {
            return Err(bad("only authority may issue"));
        }
        let p = Publication::next(roster, self.current.as_ref().map(|s| &s.body));
        let pair = Ed25519KeyPair::from_pkcs8(&self.secret()?)
            .map_err(|_| bad("invalid authority key"))?;
        self.commit(p.sign(&pair)?, now)
    }
    // Renewal operates only on the most recent signed decision, never on the
    // original installation plan. A retired key cannot return on the next tick.
    pub fn refresh(&mut self, now: i64, retire: Option<(&str, u64)>) -> Result<Value> {
        if self.identity.local.is_some() {
            return Err(bad("authority required"));
        }
        let mut next = self
            .current
            .as_ref()
            .ok_or_else(|| bad("missing roster"))?
            .body
            .roster
            .clone();
        if let Some((id, version)) = retire {
            if version != next.version || next.member(id).is_none() {
                return Err(bad("review latest roster before retirement"));
            }
            next.devices.retain(|m| m.id != id);
        }
        let count = next.devices.len();
        next.devices.retain(|m| m.expires_unix > now);
        if retire.is_none()
            && next.devices.len() == count
            && next.expires_unix > now
            && next.issued_unix.saturating_add(900) > now
        {
            return self.status(now);
        }
        next.routes.retain(|r| {
            next.devices.iter().any(|m| m.id == r.source)
                && next.devices.iter().any(|m| m.id == r.target)
        });
        next.version = next
            .version
            .checked_add(1)
            .ok_or_else(|| bad("version overflow"))?;
        next.issued_unix = (now - 2).max(next.issued_unix);
        next.expires_unix = next
            .issued_unix
            .checked_add(WEEK)
            .ok_or_else(|| bad("time overflow"))?;
        self.publish(next, now)
    }
    pub fn apply(&mut self, s: Signed, now: i64) -> Result<Value> {
        if self.identity.local.is_none() {
            return Err(bad("device store required"));
        }
        self.commit(s, now)
    }
    fn commit(&mut self, s: Signed, now: i64) -> Result<Value> {
        s.verify(&self.identity.root)?;
        self.clock(now)?;
        let v = s.body.roster.version;
        let digest = s.body.digest()?;
        if v == self.floor.version && digest == self.floor.digest {
            return self.status(now);
        }
        s.body.validate(
            self.current.as_ref().map(|s| &s.body),
            &self.identity.network,
            &self.identity.root,
            now,
        )?;
        write_json(&self.dir.join("current.signed"), &s)?;
        self.save_floor(v, digest)?;
        self.current = Some(s);
        self.status(now)
    }
    fn checked(&mut self, now: i64) -> Result<&Publication> {
        self.clock(now)?;
        let p = &self
            .current
            .as_ref()
            .ok_or_else(|| bad("missing roster"))?
            .body;
        p.validate(None, &self.identity.network, &self.identity.root, now)?;
        Ok(p)
    }
    pub fn status(&mut self, now: i64) -> Result<Value> {
        let p = self.checked(now)?;
        let r = &p.roster;
        Ok(
            json!({"stage":"verified","version":r.version,"expires_unix":r.expires_unix,"devices":r.devices.len(),"routes":r.routes.len()}),
        )
    }
    pub fn binding(&mut self, r: &Route, client: bool, now: i64) -> Result<Binding> {
        let who = if client { &r.source } else { &r.target };
        if self.identity.local.as_ref() != Some(who) {
            return Err(bad("wrong device for route"));
        }
        let root = self.identity.root.clone();
        let b = self.checked(now)?.binding(r, &root, now)?;
        if key(&self.identity.public)? != if client { b.source } else { b.target } {
            return Err(bad("local key not registered"));
        }
        Ok(b)
    }
}
