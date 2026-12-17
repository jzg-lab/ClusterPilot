//! Existing v1 wire protocol. Field order and map key order are signed.
//! Registration data is local. No report controls membership or business grants.
use crate::gateway::{read, sha};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::signature::{ED25519, Ed25519KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    io,
    path::Path,
};
pub mod roster;

pub const MAX: u64 = (1 << 53) - 1;
pub const REPORT: &str = "clusterpilot links/v1 report\0";
pub const PUBLISHER: &str = "clusterpilot/publisher/report/v1\0";
pub fn now() -> i64 {
    (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}
pub fn bad() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "unverified or inconsistent network state",
    )
}
pub fn hex(raw: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(raw.len() * 2);
    for n in raw {
        write!(out, "{n:02x}").unwrap()
    }
    out
}
pub fn check_hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|x| x.is_ascii_hexdigit() && !x.is_ascii_uppercase())
}
pub fn label(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
pub fn valid_key(k: &str) -> bool {
    STANDARD
        .decode(k)
        .is_ok_and(|v| v.len() == 32 && v != [0; 32] && STANDARD.encode(&v) == k)
}
pub fn encode<T: Serialize>(v: &T) -> io::Result<Vec<u8>> {
    Ok(serde_json::to_string(v)?
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
        .into_bytes())
}
pub fn decode<T: DeserializeOwned + Serialize>(raw: &[u8], limit: usize) -> io::Result<T> {
    if raw.len() > limit {
        return Err(bad());
    }
    let v = serde_json::from_slice(raw).map_err(|_| bad())?;
    if encode(&v)? != raw.trim_ascii() {
        return Err(bad());
    }
    Ok(v)
}
pub fn file<T: DeserializeOwned + Serialize>(
    p: &Path,
    limit: usize,
    private: bool,
) -> io::Result<T> {
    decode(
        &read(p, limit as u64, if private { 0o077 } else { 0o022 })?,
        limit,
    )
}
pub fn message(prefix: &str, data: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut raw = prefix.as_bytes().to_vec();
    raw.extend(encode(data)?);
    Ok(raw)
}
pub fn verify(key: &str, sig: &str, data: &[u8]) -> bool {
    let (Ok(key), Ok(sig)) = (STANDARD.decode(key), STANDARD.decode(sig)) else {
        return false;
    };
    key.len() == 32
        && key != [0; 32]
        && sig.len() == 64
        && UnparsedPublicKey::new(&ED25519, key)
            .verify(data, &sig)
            .is_ok()
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Packet<T> {
    pub report: T,
    pub signature: String,
}
impl<T: Serialize> Packet<T> {
    pub fn sign(report: T, prefix: &str, key: &Ed25519KeyPair) -> io::Result<Self> {
        let signature = STANDARD.encode(key.sign(&message(prefix, &report)?));
        Ok(Self { report, signature })
    }
    pub fn verifies(&self, prefix: &str, key: &str) -> bool {
        message(prefix, &self.report).is_ok_and(|b| verify(key, &self.signature, &b))
    }
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Host {
    pub incarnation: u64,
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub domain: String,
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Deployment {
    pub generation: u64,
    pub controller: String,
    pub contacts: [String; 2],
    pub admission_source: String,
    pub publisher_relay: String,
    pub hosts: Map<String, Host>,
}
#[derive(Clone, Debug)]
pub struct Topology {
    pub config: Deployment,
    pub members: Vec<String>,
    pub binding: String,
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub revision: u64,
    pub primary: String,
    pub standby: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub topology: String,
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Report {
    pub node: String,
    pub boot: String,
    pub at_ms: i64,
    pub policy: Policy,
    pub links: Map<String, String>,
    pub paths: Map<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub admission: String,
}
impl Report {
    pub fn fresh(&self, t: i64) -> bool {
        self.at_ms > t - 75000 && self.at_ms <= t + 5000
    }
    pub fn link(&self, k: &str) -> &str {
        self.links.get(k).map_or("", String::as_str)
    }
}
impl Topology {
    pub fn pilot() -> Self {
        let d = Deployment {
            generation: 1,
            controller: "A".into(),
            contacts: ["B".into(), "D".into()],
            admission_source: "B".into(),
            publisher_relay: "D".into(),
            hosts: ["A", "B", "C", "D", "Mac"]
                .into_iter()
                .map(|id| {
                    (
                        id.into(),
                        Host {
                            incarnation: 1,
                            kind: if id == "D" { "relay" } else { "member" }.into(),
                            domain: String::new(),
                        },
                    )
                })
                .collect(),
        };
        let mut t = Self::new(d).unwrap();
        t.binding.clear();
        t
    }
    pub fn new(config: Deployment) -> io::Result<Self> {
        let d = &config;
        if !(1..=MAX).contains(&d.generation)
            || d.contacts[0] == d.contacts[1]
            || d.controller == d.admission_source
            || !d.contacts.contains(&d.publisher_relay)
        {
            return Err(bad());
        }
        let mut members = vec![];
        let mut seen = Set::new();
        for (id, h) in &d.hosts {
            let name = id.to_ascii_lowercase();
            if !label(id)
                || name.starts_with("physical-")
                || matches!(name.as_str(), "direct" | "absent" | "unknown" | "catalog")
                || !seen.insert(name)
                || !(1..=MAX).contains(&h.incarnation)
                || !h.domain.is_empty() && !label(&h.domain)
            {
                return Err(bad());
            }
            match h.kind.as_str() {
                "member" => members.push(id.clone()),
                "relay" | "retired" => {}
                _ => return Err(bad()),
            }
        }
        if !members.contains(&d.controller)
            || !members.contains(&d.admission_source)
            || d.contacts
                .iter()
                .any(|c| d.hosts.get(c).is_none_or(|h| h.kind == "retired"))
        {
            return Err(bad());
        }
        let binding = hex(&sha(&encode(d)?));
        Ok(Self {
            config,
            members,
            binding,
        })
    }
    pub fn initial(&self) -> Policy {
        Policy {
            revision: 1,
            primary: self.config.contacts[0].clone(),
            standby: self.config.contacts[1].clone(),
            topology: self.binding.clone(),
        }
    }
    pub fn allows(&self, p: &Policy) -> bool {
        (1..=MAX).contains(&p.revision)
            && p.topology == self.binding
            && p.primary != p.standby
            && self.config.contacts.contains(&p.primary)
            && self.config.contacts.contains(&p.standby)
    }
    pub fn verify(&self, p: &Packet<Report>, boot: &str, key: &str, t: i64) -> bool {
        let r = &p.report;
        if r.boot != boot
            || r.at_ms < t - 20000
            || r.at_ms > t + 5000
            || !self.members.contains(&r.node)
            || !self.allows(&r.policy)
            || r.links.len() != 2
            || r.paths.len() + 1 != self.members.len()
        {
            return false;
        }
        if !r.admission.is_empty()
            && (r.node != self.config.admission_source
                || r.admission != "unconfirmed" && !check_hex(&r.admission, 64))
        {
            return false;
        }
        for c in &self.config.contacts {
            let link = r.link(c);
            if c == &r.node {
                if link != "self" {
                    return false;
                }
            } else if !matches!(link, "up" | "down" | "missing" | "unknown") {
                return false;
            }
        }
        for id in &self.members {
            if id == &r.node {
                continue;
            }
            let Some(via) = r.paths.get(id) else {
                return false;
            };
            if !matches!(via.as_str(), "direct" | "unknown" | "absent")
                && (!self.config.contacts.contains(via)
                    || via == id
                    || via == &r.node
                    || r.link(via) != "up")
            {
                return false;
            }
        }
        p.verifies(REPORT, key)
    }
}
pub mod admission;
pub mod exit;
