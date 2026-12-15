//! Public EasyTier credential fields shared by both approval protocols.
//! Keep the v1 signature bytes and projection identical across migrations.
use crate::state_io::{Result, bad, id, key};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

const PREFIX: &[u8] = b"clusterpilot membership v1\0";
// This profile deliberately has no field for a secret, proxy CIDR, relay or group grant.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub id: String,
    pub pubkey: String,
    pub created_at_unix: i64,
    pub expiry_unix: i64,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub network: String,
    pub version: u64,
    pub issued_unix: i64,
    pub expires_unix: i64,
    pub members: Vec<Member>,
}
impl Policy {
    pub fn check(&self, network: &str, now: i64) -> Result<()> {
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
    pub fn message(&self) -> Result<Vec<u8>> {
        let mut out = PREFIX.to_vec();
        serde_json::to_writer(&mut out, self)?;
        Ok(out)
    }
    pub fn projection(&self, now: i64) -> BTreeMap<&str, Value> {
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

// The upstream CLI omits public keys. Treat this check only as evidence of the
// metadata visible to the running contact, never a proof of key rotation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeList {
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
    pub fn matches(&self, policy: &Policy, now: i64) -> bool {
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
