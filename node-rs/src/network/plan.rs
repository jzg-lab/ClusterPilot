//! Network administration has its own trust root and keys. The owner chooses
//! the managers. Roles never imply a service grant or possession of an ET secret.
use super::*;
use crate::membership::{Member, Policy};
use std::{
    collections::{HashMap, HashSet},
    net::{Ipv4Addr, SocketAddrV4},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Device {
    pub id: String,
    pub incarnation: u64,
    pub domain: String,
    pub public: String,
    pub ipv4: Ipv4Addr,
    pub sync: SocketAddrV4,
    // A management-only device need not have EasyTier membership.
    pub credential: Option<Member>,
    pub registration: Registration,
}

// Proof of possession of the network-control key. The EasyTier public key
// is part of the signed request. Its actual use is checked independently
// against the live handshake. Revocation never needs the member to consent.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Registration {
    key: Option<String>,
    signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Enrollment {
    pub incarnation: u64,
    pub domain: String,
    pub ipv4: Ipv4Addr,
    pub sync: SocketAddrV4,
    pub credential: Option<Member>,
}

impl Enrollment {
    pub fn request(self, s: &Store) -> Result<Device> {
        let id = s
            .trust
            .node
            .clone()
            .ok_or_else(|| bad("device identity required"))?;
        if !name(&id) || !name(&self.domain) || self.incarnation == 0 || self.incarnation > MAX_SAFE
        {
            return Err(bad("invalid membership request"));
        }
        let public = s.local.public.clone();
        let key = self.credential.as_ref().map(|m| m.pubkey.clone());
        let signature = s.local.sign(
            "enrollment",
            &(
                &s.trust.network,
                &s.trust.root,
                &id,
                self.incarnation,
                &self.domain,
                &public,
                &key,
            ),
        )?;
        Ok(Device {
            id,
            public,
            domain: self.domain,
            incarnation: self.incarnation,
            ipv4: self.ipv4,
            sync: self.sync,
            credential: self.credential,
            registration: Registration { key, signature },
        })
    }
}

// A shared relay is NOT an enrolled participant in the control protocol.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Contact {
    pub id: String,
    pub domain: String,
    pub endpoint: SocketAddrV4,
    pub relay_only: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    pub network: String,
    pub version: u64,
    pub previous: String,
    pub issued_unix: i64,
    pub expires_unix: i64,
    pub managers: Vec<String>,
    pub publishers: Vec<String>,
    // In preference order. The first reachable contact is not necessarily
    // the forwarder for a particular pair of devices.
    pub contacts: Vec<Contact>,
    pub devices: Vec<Device>,
}

const MAX_SAFE: u64 = (1 << 53) - 1;

fn name(s: &str) -> bool {
    id(s)
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.len() <= 64
        && !matches!(
            s.to_ascii_lowercase().as_str(),
            "direct" | "unknown" | "absent"
        )
}

impl Plan {
    // A restrictive input for a host-owned overlay filter. Only addresses
    // from the verified local decision are eligible, and other service ACLs
    // and cryptographic authentication must still be enforced separately.
    pub fn ingress(&self, local: &Local, now: i64) -> Result<Value> {
        let me = self.device(&local.id)?;
        if !local.registered(self) {
            return Err(bad("local device is retired"));
        }
        // A control-only registration is not permission to originate mesh
        // packets. Publishers have a distinct, owner-designated ET identity.
        let limit = |d: &Device| match &d.credential {
            Some(m) => m.expiry_unix.min(self.expires_unix),
            None if self.publisher(&d.id) => self.expires_unix,
            None => 0,
        };
        let mut peers = vec![];
        if self.live(now).is_ok() && limit(me) > now {
            for d in &self.devices {
                let until = limit(d).min(limit(me));
                if d.id != me.id && until > now {
                    peers.push(json!({"ipv4":d.ipv4,"expires_unix":until}));
                }
            }
        }
        Ok(json!({"head":Head::of(self)?,"ipv4":me.ipv4,"sources":peers}))
    }

    // Private startup input only. Never copy this projection to status,
    // observations or audit. A control key alone does not grant mesh access.
    pub fn contacts_for(
        &self,
        local: &Local,
        member_public: Option<&str>,
        now: i64,
    ) -> Result<Value> {
        self.live(now)?;
        let d = self.device(&local.id)?;
        if !local.registered(self) {
            return Err(bad("local device has been replaced"));
        }
        let until = match member_public {
            Some(public) => {
                let m = d
                    .credential
                    .as_ref()
                    .filter(|m| m.expiry_unix > now && m.pubkey == public)
                    .ok_or_else(|| bad("wrong or expired local mesh identity"))?;
                m.expiry_unix.min(self.expires_unix)
            }
            None if self.publisher(&d.id) => self.expires_unix,
            None => return Err(bad("designated publisher or member public key required")),
        };
        let peers: Vec<_> = self
            .contacts
            .iter()
            .filter(|c| c.id != d.id)
            .map(|c| json!({"id":c.id,"url":format!("tcp://{}",c.endpoint)}))
            .collect();
        Ok(
            json!({"network":self.network,"head":Head::of(self)?,"device":d.id,
            "incarnation":d.incarnation,"ipv4":d.ipv4,"expires_unix":until,"peers":peers}),
        )
    }
    pub fn digest(&self) -> Result<String> {
        digest("plan", self)
    }
    pub fn get(&self, who: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == who)
    }
    pub fn device(&self, who: &str) -> Result<&Device> {
        self.get(who).ok_or_else(|| bad("unknown device"))
    }
    pub fn manager(&self, who: &str) -> bool {
        self.managers.iter().any(|m| m == who)
    }
    pub fn publisher(&self, who: &str) -> bool {
        self.publishers.iter().any(|m| m == who)
    }
    pub fn policy(&self) -> Policy {
        Policy {
            network: self.network.clone(),
            version: self.version,
            issued_unix: self.issued_unix,
            expires_unix: self.expires_unix,
            members: self
                .devices
                .iter()
                .filter_map(|d| d.credential.clone())
                // Keep expired registrations in the signed directory, never
                // in a later publication. History::check only allows these
                // to be carried forward byte-for-byte from a prior decision.
                .filter(|m| m.expiry_unix > self.issued_unix)
                .collect(),
        }
    }
    pub fn live(&self, now: i64) -> Result<()> {
        self.policy().check(&self.network, now)
    }
    pub fn protected_change(&self, old: &Plan) -> bool {
        self.managers != old.managers || self.publishers != old.publishers
    }
    pub fn check(&self, network: &str, root: &str) -> Result<()> {
        self.policy().check(network, self.issued_unix)?;
        if !name(network)
            || self.version > MAX_SAFE
            || self.devices.len() > 128
            || self.managers.is_empty()
            || self.managers.len() > 15
            || self.contacts.len() > 16
            || self.publishers.len() > 128
            || serde_json::to_vec(self)?.len() > 128 * 1024
        {
            return Err(bad("invalid network, size or manager count"));
        }
        let mut names = HashSet::new();
        let mut ips = HashSet::new();
        let mut endpoints = HashSet::new();
        let mut keys = HashSet::from([key(root)?]);
        let local = self
            .devices
            .first()
            .is_some_and(|d| d.sync.ip().is_loopback());
        for d in &self.devices {
            verify(
                &d.public,
                "enrollment",
                &(
                    network,
                    root,
                    &d.id,
                    d.incarnation,
                    &d.domain,
                    &d.public,
                    &d.registration.key,
                ),
                &d.registration.signature,
            )?;
            if let Some(m) = &d.credential
                && d.registration.key.as_ref() != Some(&m.pubkey)
            {
                return Err(bad("unregistered EasyTier credential"));
            }
            if !name(&d.id)
                || !name(&d.domain)
                || !names.insert(d.id.to_ascii_lowercase())
                || d.incarnation == 0
                || d.incarnation > MAX_SAFE
                || !d.ipv4.is_private()
                || !ips.insert(d.ipv4)
                || d.sync.port() == 0
                || !endpoints.insert(d.sync)
                || (local && !d.sync.ip().is_loopback())
                || (!local && *d.sync.ip() != d.ipv4)
                || !keys.insert(key(&d.public)?)
                || STANDARD.encode(key(&d.public)?) != d.public
            {
                return Err(bad("duplicate or invalid device, address or control key"));
            }
            if let Some(m) = &d.credential
                && (!keys.insert(key(&m.pubkey)?) || STANDARD.encode(key(&m.pubkey)?) != m.pubkey)
            {
                return Err(bad("credential key reused"));
            }
        }
        for set in [&self.managers, &self.publishers] {
            let mut seen = HashSet::new();
            for role in set {
                if self.get(role).is_none() || !seen.insert(role) {
                    return Err(bad("role requires distinct enrolled devices"));
                }
            }
        }
        let mut contacts = HashSet::new();
        for c in &self.contacts {
            let ip = c.endpoint.ip();
            if !name(&c.id)
                || !name(&c.domain)
                || !contacts.insert(&c.id)
                || c.endpoint.port() == 0
                || !endpoints.insert(c.endpoint)
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_broadcast()
                || ip.is_link_local()
                || ip.is_loopback() != local
            {
                return Err(bad("ambiguous or invalid contact"));
            }
            if c.relay_only {
                if !names.insert(c.id.to_ascii_lowercase()) {
                    return Err(bad("relay cannot also be an enrolled device"));
                }
            } else if self.device(&c.id)?.domain != c.domain {
                return Err(bad("wrong contact fault domain"));
            }
        }
        Ok(())
    }
}

// Rebuilt from the verified chain, never supplied as part of a candidate.
// A missing intermediate version cannot hide the retirement of a key.
#[derive(Default, Clone)]
pub(super) struct History {
    last: HashMap<String, u64>,
    keys: HashSet<String>,
    labels: HashSet<String>,
    credentialed: HashSet<String>,
}

impl History {
    pub fn remember(&mut self, p: &Plan) {
        for d in &p.devices {
            self.last.insert(d.id.to_ascii_lowercase(), d.incarnation);
            self.keys.insert(d.public.clone());
            if let Some(m) = &d.credential {
                self.credentialed.insert(d.public.clone());
                self.keys.insert(m.pubkey.clone());
                self.labels.insert(m.id.clone());
            }
        }
    }
    pub fn check(&self, old: Option<&Plan>, next: &Plan) -> Result<()> {
        if let Some(prev) = old {
            if next.previous != prev.digest()?
                || next.version != prev.version + 1
                || next.issued_unix < prev.issued_unix
                || next.network != prev.network
            {
                return Err(bad("wrong parent, time or version"));
            }
            // Registration precedes promotion. Never inherit management or
            // publisher status merely by reusing a device's display name.
            for who in next.managers.iter().chain(&next.publishers) {
                if prev.device(who)?.public != next.device(who)?.public {
                    return Err(bad("enroll the new identity before promotion"));
                }
            }
        } else if !next.previous.is_empty() || next.version != 1 {
            return Err(bad("expected network genesis"));
        }
        for d in &next.devices {
            if let Some(before) = old.and_then(|p| p.get(&d.id))
                && d.incarnation == before.incarnation
            {
                if before.public != d.public || before.domain != d.domain {
                    return Err(bad("changed device identity without re-enrollment"));
                }
                match (&before.credential, &d.credential) {
                    (Some(a), Some(b)) if a == b => continue,
                    (Some(_), Some(_)) => {
                        return Err(bad("credential rotation requires re-enrollment"));
                    }
                    _ => {}
                }
            } else {
                let last = self
                    .last
                    .get(&d.id.to_ascii_lowercase())
                    .copied()
                    .unwrap_or(0);
                if d.incarnation != last + 1 || self.keys.contains(&d.public) {
                    return Err(bad("wrong incarnation or retired key"));
                }
            }
            if let Some(m) = &d.credential
                && (m.expiry_unix <= next.issued_unix
                    || self.labels.contains(&m.id)
                    || self.keys.contains(&m.pubkey)
                    || self.credentialed.contains(&d.public))
            {
                return Err(bad("expired or retired EasyTier credential"));
            }
        }
        Ok(())
    }
}
