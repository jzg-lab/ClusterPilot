//! Owner state v1 is shared with the previous release. Persist trusted browsers
//! only. A restart always discards recent verification and pending challenges.
use super::passkey::{self, Pending};
use super::{atomic, random, read, sha};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
use subtle::ConstantTimeEq;
use time::{Duration, OffsetDateTime as Time};
use webauthn_rs_core::WebauthnCore;
pub type Hash = [u8; 32];
pub const TRUST: Duration = Duration::days(30);
const RECENT: Duration = Duration::minutes(5);
pub const MAX_KEYS: usize = 12;
const MAX_BROWSERS: usize = 32;
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Limited,
    Denied,
    Verify,
    Full,
    Name,
    Gone,
    Save,
}
pub type Result<T> = std::result::Result<T, Error>;
pub fn id<const N: usize>() -> Result<String> {
    Ok(URL_SAFE_NO_PAD.encode(random::<N>().map_err(|_| Error::Save)?))
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    alias: String,
    #[serde(with = "time::serde::rfc3339")]
    created: Time,
}
impl Entry {
    pub fn new(name: &str, now: Time) -> Result<Self> {
        Ok(Self {
            id: id::<16>()?,
            name: name.into(),
            alias: String::new(),
            created: now,
        })
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Browser {
    #[serde(flatten)]
    pub label: Entry,
    #[serde(with = "time::serde::rfc3339")]
    until: Time,
    remember: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    key: String,
    pub digest: Hash,
    #[serde(skip)]
    verified: Option<Time>,
}
impl Browser {
    pub fn fresh(&self, now: Time) -> bool {
        self.verified.is_some_and(|t| now < t) && now >= self.label.created
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Key {
    #[serde(flatten)]
    pub label: Entry,
    pub credential: Value,
}
fn nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Vec<T>, D::Error> {
    Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    version: u32,
    pub handle: String,
    #[serde(deserialize_with = "nullable")]
    pub keys: Vec<Key>,
    #[serde(deserialize_with = "nullable")]
    browsers: Vec<Browser>,
}
impl State {
    fn check(&self) -> Result<()> {
        if self.version != 1
            || STANDARD
                .decode(&self.handle)
                .map_or(true, |d| d.len() != 32)
            || self.keys.len() > MAX_KEYS
            || self.browsers.len() > MAX_BROWSERS
        {
            return Err(Error::Save);
        }
        let mut ids = HashSet::new();
        let mut creds = HashSet::new();
        let mut hashes = HashSet::new();
        for k in &self.keys {
            if k.label.id.len() != 22
                || !ids.insert(&k.label.id)
                || !creds.insert(passkey::from_disk(&k.credential)?.cred_id)
            {
                return Err(Error::Save);
            }
        }
        for b in &self.browsers {
            if b.label.id.len() != 22
                || !ids.insert(&b.label.id)
                || !b.remember
                || b.digest == [0; 32]
                || !hashes.insert(b.digest)
                || b.label.created.checked_add(TRUST) != Some(b.until)
                || !b.key.is_empty() && !self.keys.iter().any(|k| k.label.id == b.key)
            {
                return Err(Error::Save);
            }
        }
        Ok(())
    }
    pub fn active(&self, now: Time) -> Self {
        let mut s = self.clone();
        s.browsers.retain(|b| now < b.until);
        s
    }
}
struct Grant {
    sum: Hash,
    created: Time,
    until: Time,
}
pub struct Sessions {
    pub(super) path: PathBuf,
    pub state: State,
    grants: [Option<Grant>; 2],
    attempts: HashMap<String, u8>,
    window: Option<Time>,
    total: u32,
    pub pending: HashMap<Hash, Pending>,
    pub auth: WebauthnCore,
}
impl Sessions {
    pub fn open(path: PathBuf, rp: &str, origin: &str) -> Result<Self> {
        let auth = passkey::authenticator(rp, origin)?;
        let exists = path.try_exists().map_err(|_| Error::Save)?;
        let state = if exists {
            let raw = read(&path, 2 << 20, 0o077).map_err(|_| Error::Save)?;
            let s: State = serde_json::from_slice(&raw).map_err(|_| Error::Save)?;
            s.check()?;
            s.active(Time::now_utc())
        } else {
            if path.symlink_metadata().is_ok() {
                return Err(Error::Save);
            }
            State {
                version: 1,
                handle: STANDARD.encode(random::<32>().map_err(|_| Error::Save)?),
                keys: vec![],
                browsers: vec![],
            }
        };
        let mut this = Self {
            path,
            state,
            auth,
            grants: [None, None],
            attempts: HashMap::new(),
            window: None,
            total: 0,
            pending: HashMap::new(),
        };
        if !exists {
            this.commit(this.state.clone())?
        }
        Ok(this)
    }
    pub fn commit(&mut self, next: State) -> Result<()> {
        let mut disk = next.clone();
        disk.browsers.retain(|b| b.remember);
        disk.check()?;
        let raw = serde_json::to_vec(&disk).map_err(|_| Error::Save)?;
        if raw.len() > 2 << 20 {
            return Err(Error::Save);
        }
        atomic(&self.path, &raw).map_err(|_| Error::Save)?;
        self.state = next;
        Ok(())
    }
    pub fn issue(&mut self, transfer: bool, now: Time) -> Result<String> {
        let (raw, ttl) = if transfer {
            (id::<32>()?, Duration::minutes(1))
        } else {
            let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
            let code = random::<12>()
                .map_err(|_| Error::Save)?
                .iter()
                .map(|v| alphabet[(v & 31) as usize] as char)
                .collect::<String>();
            (code, RECENT)
        };
        self.grants[usize::from(transfer)] = Some(Grant {
            sum: sha(raw.as_bytes()),
            created: now,
            until: now + ttl,
        });
        Ok(if transfer {
            raw
        } else {
            format!("{}-{}-{}", &raw[..4], &raw[4..8], &raw[8..])
        })
    }
    pub fn lookup(&self, login: &str, now: Time) -> Option<&Browser> {
        if login.is_empty() {
            return None;
        }
        let sum = sha(login.as_bytes());
        self.state
            .browsers
            .iter()
            .find(|b| bool::from(b.digest.ct_eq(&sum)) && b.label.created <= now && now < b.until)
    }
    pub fn verified(&self, login: &str, now: Time) -> Result<&Browser> {
        let b = self.lookup(login, now).ok_or(Error::Denied)?;
        if !b.fresh(now) {
            return Err(Error::Verify);
        }
        Ok(b)
    }
    pub fn exchange(
        &mut self,
        raw: &str,
        source: &str,
        transfer: bool,
        opts: Login<'_>,
        now: Time,
    ) -> Result<String> {
        if self.window.is_none_or(|t| now >= t) {
            self.attempts.clear();
            self.window = Some(now + Duration::minutes(1));
            self.total = 0
        }
        if self.total >= 180 || self.attempts.get(source).copied().unwrap_or(0) >= 8 {
            return Err(Error::Limited);
        }
        self.total += 1;
        *self.attempts.entry(source.into()).or_default() += 1;
        let g = &mut self.grants[usize::from(transfer)];
        let value = if transfer {
            raw.into()
        } else {
            raw.trim().replace(['-', ' '], "").to_ascii_uppercase()
        };
        if !g.as_ref().is_some_and(|g| {
            g.created <= now && now < g.until && bool::from(sha(value.as_bytes()).ct_eq(&g.sum))
        }) {
            return Err(Error::Denied);
        }
        *g = None;
        self.attempts.remove(source);
        self.start(self.state.active(now), opts, String::new(), now)
    }
    pub fn start(
        &mut self,
        mut next: State,
        opts: Login<'_>,
        key: String,
        now: Time,
    ) -> Result<String> {
        let token = id::<32>()?;
        let mut label = Entry::new(opts.name, now)?;
        if let Some(b) = self.lookup(opts.previous, now) {
            label.id.clone_from(&b.label.id);
            label.alias.clone_from(&b.label.alias)
        }
        let prev = sha(opts.previous.as_bytes());
        next.browsers.retain(|b| b.digest != prev);
        let same = |b: &Browser| b.remember == opts.remember;
        if next.browsers.iter().filter(|b| same(b)).count() >= MAX_BROWSERS
            && let Some(i) = next.browsers.iter().position(same)
        {
            next.browsers.remove(i);
        }
        next.browsers.push(Browser {
            label,
            key,
            remember: opts.remember,
            until: now
                + if opts.remember {
                    TRUST
                } else {
                    Duration::hours(12)
                },
            verified: Some(now + RECENT),
            digest: sha(token.as_bytes()),
        });
        self.commit(next)?;
        Ok(token)
    }
    pub fn revoke_all(&mut self) -> Result<()> {
        self.grants = [None, None];
        self.pending.clear();
        let mut next = self.state.clone();
        next.browsers.clear();
        self.commit(next)
    }
    pub fn revoke(&mut self, login: &str) -> Result<()> {
        let mut next = self.state.clone();
        next.browsers.retain(|b| b.digest != sha(login.as_bytes()));
        if next.browsers.len() == self.state.browsers.len() {
            return Ok(());
        }
        self.commit(next)
    }
    pub fn access(&self, login: &str, now: Time) -> Result<Value> {
        let current = self.lookup(login, now).ok_or(Error::Denied)?;
        let mut browsers = vec![];
        for b in &self.state.browsers {
            if now >= b.until {
                continue;
            }
            let mut row = json!(b.label);
            row["current"] = json!(b.label.id == current.label.id);
            row["remember"] = json!(b.remember);
            row["until"] = json!(b)["until"].take();
            browsers.push(row)
        }
        let mut data = json!({"fresh":current.fresh(now),"browsers":browsers,"keys":self.state.keys.iter().map(|k|&k.label).collect::<Vec<_>>()});
        if !current.key.is_empty() {
            data["currentKey"] = json!(current.key)
        }
        Ok(data)
    }
    pub fn trust(&mut self, login: &str, now: Time) -> Result<String> {
        let b = self.verified(login, now)?.clone();
        if b.remember {
            return Err(Error::Denied);
        }
        self.start(
            self.state.active(now),
            Login {
                previous: login,
                name: &b.label.name,
                remember: true,
            },
            b.key,
            now,
        )
    }
    pub fn rename(&mut self, login: &str, id: &str, alias: &str, now: Time) -> Result<()> {
        self.verified(login, now)?;
        let alias = alias.trim();
        if alias.chars().count()>24||alias.chars().any(|c|c.is_control()||matches!(c,'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')){return Err(Error::Name)}
        let mut next = self.state.active(now);
        let item = next
            .keys
            .iter_mut()
            .map(|k| &mut k.label)
            .chain(next.browsers.iter_mut().map(|b| &mut b.label))
            .find(|e| e.id == id)
            .ok_or(Error::Gone)?;
        item.alias = alias.into();
        self.commit(next)
    }
    pub fn remove(&mut self, login: &str, kind: &str, id: &str, now: Time) -> Result<bool> {
        let current = self.verified(login, now)?;
        let mut next = self.state.active(now);
        let out = match kind {
            "others" => {
                next.browsers.retain(|b| b.label.id == current.label.id);
                false
            }
            "browser" if !id.is_empty() => {
                next.browsers.retain(|b| b.label.id != id);
                id == current.label.id
            }
            "key" if !id.is_empty() => {
                next.keys.retain(|k| k.label.id != id);
                next.browsers.retain(|b| b.key != id);
                current.key == id
            }
            _ => return Err(Error::Denied),
        };
        self.commit(next)?;
        Ok(out)
    }
}
#[derive(Clone, Copy)]
pub struct Login<'a> {
    pub previous: &'a str,
    pub name: &'a str,
    pub remember: bool,
}
