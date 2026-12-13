//! Device authority uses its own keys and signing context. Nobody needs the
//! EasyTier network secret to check the roster or prove a device identity.
use super::state_io::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{
    digest,
    signature::{ED25519, Ed25519KeyPair, UnparsedPublicKey},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};

const DOMAIN: &[u8] = b"clusterpilot device route authority v1\0";
pub const WEEK: i64 = 604800;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub id: String,
    pub public: String,
    pub expires_unix: i64,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub source: String,
    pub target: String,
    pub service: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roster {
    pub network: String,
    pub version: u64,
    pub issued_unix: i64,
    pub expires_unix: i64,
    pub devices: Vec<Device>,
    pub routes: Vec<Route>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publication {
    pub roster: Roster,
    // The signer remembers retired keys even if a disconnected member misses
    // the publication in which a key disappeared. They cannot be re-enrolled.
    pub retired: BTreeSet<String>,
    // Independent route generations let unrelated channels survive a change.
    pub since: Vec<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    pub body: Publication,
    pub signature: String,
}

impl Roster {
    pub fn member(&self, name: &str) -> Option<&Device> {
        self.devices.iter().find(|v| v.id == name)
    }
    fn check(&self, network: &str, root: &str, now: i64) -> Result<()> {
        if self.network != network
            || !id(network)
            || self.version == 0
            || self.issued_unix <= 0
            || self.issued_unix > now
            || self.expires_unix <= now
            || self.expires_unix.saturating_sub(self.issued_unix) > WEEK
            || self.devices.len() > 1024
            || self.routes.len() > 4096
        {
            return Err(bad("invalid network, version, size or validity window"));
        }
        let mut ids = HashSet::new();
        let mut keys = HashSet::new();
        keys.insert(key(root)?);
        for m in &self.devices {
            if !id(&m.id)
                || !ids.insert(&m.id)
                || !keys.insert(key(&m.public)?)
                || m.expires_unix <= self.issued_unix
            {
                return Err(bad("duplicate or invalid device"));
            }
        }
        let mut seen = HashSet::new();
        for r in &self.routes {
            if !seen.insert(r)
                || r.source == r.target
                || !ids.contains(&r.source)
                || !ids.contains(&r.target)
                || !id(&r.service)
            {
                return Err(bad("unexpected route"));
            }
        }
        Ok(())
    }
}

impl Publication {
    fn message(&self) -> Result<Vec<u8>> {
        let mut data = DOMAIN.to_vec();
        serde_json::to_writer(&mut data, self)?;
        Ok(data)
    }
    pub fn digest(&self) -> Result<String> {
        Ok(STANDARD.encode(digest::digest(&digest::SHA256, &self.message()?)))
    }
    fn unchanged(&self, r: &Route, new: &Roster) -> Option<u64> {
        for name in [&r.source, &r.target] {
            let before = self.roster.member(name)?;
            if before.public != new.member(name)?.public || before.expires_unix <= new.issued_unix {
                return None;
            }
        }
        if self.roster.expires_unix <= new.issued_unix {
            return None;
        }
        self.roster
            .routes
            .iter()
            .position(|old| old == r)
            .and_then(|i| self.since.get(i).copied())
    }
    pub fn next(roster: Roster, prev: Option<&Self>) -> Self {
        let mut retired = BTreeSet::new();
        if let Some(old) = prev {
            retired.clone_from(&old.retired);
            for d in &old.roster.devices {
                if !roster.member(&d.id).is_some_and(|m| m.public == d.public) {
                    retired.insert(d.public.clone());
                }
            }
        }
        let since = roster
            .routes
            .iter()
            .map(|r| {
                prev.and_then(|p| p.unchanged(r, &roster))
                    .unwrap_or(roster.version)
            })
            .collect();
        Self {
            roster,
            retired,
            since,
        }
    }
    pub fn validate(&self, prev: Option<&Self>, network: &str, root: &str, now: i64) -> Result<()> {
        let roster = &self.roster;
        roster.check(network, root, now)?;
        if self.retired.len() > 32768
            || self.retired.iter().any(|k| key(k).is_err())
            || roster
                .devices
                .iter()
                .any(|m| self.retired.contains(&m.public))
            || self.since.len() != roster.routes.len()
            || self.since.iter().any(|&v| v == 0 || v > roster.version)
        {
            return Err(bad("invalid route generation or retired key"));
        }
        if let Some(old) = prev {
            if roster.version <= old.roster.version || roster.issued_unix < old.roster.issued_unix {
                return Err(bad("older version or issue time"));
            }
            let minimum = Self::next(roster.clone(), Some(old));
            if !minimum.retired.is_subset(&self.retired)
                || self
                    .since
                    .iter()
                    .zip(minimum.since)
                    .any(|(&v, expect)| v != expect && v <= old.roster.version)
            {
                return Err(bad("lost revocation or route generation"));
            }
        }
        Ok(())
    }
    pub fn sign(self, signer: &Ed25519KeyPair) -> Result<Signed> {
        let signature = STANDARD.encode(signer.sign(&self.message()?));
        Ok(Signed {
            body: self,
            signature,
        })
    }
    pub fn binding(&self, route: &Route, root: &str, now: i64) -> Result<Binding> {
        let r = &self.roster;
        let i = r
            .routes
            .iter()
            .position(|v| v == route)
            .ok_or_else(|| bad("route denied"))?;
        let device = |name: &str| {
            r.member(name)
                .filter(|v| v.expires_unix > now)
                .ok_or_else(|| bad("inactive device"))
        };
        let src = device(&route.source)?;
        let dst = device(&route.target)?;
        if r.issued_unix > now || r.expires_unix <= now {
            return Err(bad("inactive roster"));
        }
        let context = serde_json::to_vec(&(
            root,
            &r.network,
            route,
            self.since[i],
            &src.public,
            &dst.public,
        ))?;
        let mut alpn = b"clusterpilot-device/1/".to_vec();
        alpn.extend_from_slice(digest::digest(&digest::SHA256, &context).as_ref());
        Ok(Binding {
            alpn,
            source: key(&src.public)?,
            target: key(&dst.public)?,
        })
    }
}

#[derive(PartialEq, Eq, Clone)]
pub struct Binding {
    pub alpn: Vec<u8>,
    pub source: [u8; 32],
    pub target: [u8; 32],
}
impl Signed {
    pub fn verify(&self, root: &str) -> Result<()> {
        let sig = STANDARD
            .decode(&self.signature)
            .map_err(|_| bad("invalid signature"))?;
        UnparsedPublicKey::new(&ED25519, key(root)?)
            .verify(&self.body.message()?, &sig)
            .map_err(|_| bad("bad signature"))
    }
}
