//! The gateway may project public approvals. Only the isolated forwarder
//! and recipient possess the independently installed verification pin.
use super::*;
use crate::gateway::random;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::{
    aead::{self, Aad, LessSafeKey, Nonce},
    hkdf,
};
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    os::unix::fs::PermissionsExt,
};
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};
use zeroize::{Zeroize, Zeroizing};
pub const PREFIX: &str = "cpub1-";
pub struct Keys {
    pub report: [u8; 32],
    pub delivery: [u8; 32],
    pub id: String,
}
pub fn keys(code: &str) -> io::Result<Keys> {
    let b = URL_SAFE_NO_PAD
        .decode(code.strip_prefix(PREFIX).ok_or_else(bad)?)
        .map_err(|_| bad())?;
    if b.len() != 64 || b[..32] == b[32..] || b[..32] == [0; 32] || b[32..] == [0; 32] {
        return Err(bad());
    }
    Ok(Keys {
        report: b[..32].try_into().unwrap(),
        delivery: b[32..].try_into().unwrap(),
        id: format!("F-{}", hex(&sha(&b)[..10])),
    })
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Publication {
    pub policy: clusterpilot_node::membership::Policy,
    pub signature: String,
}
impl Publication {
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        let s: Self = decode(data, 6000)?;
        let p = &s.policy;
        if p.members.is_empty()
            || p.version > MAX
            || !STANDARD.decode(&s.signature).is_ok_and(|v| v.len() == 64)
        {
            return Err(bad());
        }
        p.check(&p.network, p.issued_unix).map_err(|_| bad())?;
        Ok(s)
    }
    pub fn valid(&self, pin: &str, now: i64) -> bool {
        self.policy.check(&self.policy.network, now).is_ok()
            && self.policy.members.iter().all(|m| m.expiry_unix > now)
            && self
                .policy
                .message()
                .is_ok_and(|b| verify(pin, &self.signature, &b))
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub relay: String,
    pub id: String,
    pub revision: u64,
    pub network: String,
    pub authority: String,
    pub pin: String,
    pub address: String,
    pub issued: i64,
}
impl Drop for Assignment {
    fn drop(&mut self) {
        self.authority.zeroize()
    }
}
fn derived(secret: [u8; 32], peer: [u8; 32], code: &str) -> io::Result<LessSafeKey> {
    let shared = Zeroizing::new(x25519(secret, peer));
    if *shared == [0; 32] {
        return Err(bad());
    }
    let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, &[]);
    let prk = salt.extract(&shared[..]);
    let ctx = [b"clusterpilot/assignment/v1\0".as_slice(), code.as_bytes()];
    let okm = prk.expand(&ctx, &aead::AES_256_GCM).map_err(|_| bad())?;
    Ok(LessSafeKey::new(aead::UnboundKey::from(okm)))
}
impl Assignment {
    pub fn valid(&self, id: &str) -> bool {
        let Ok(addr) = self.address.parse::<Ipv4Addr>() else {
            return false;
        };
        let Ok(relay) = self.relay.parse::<SocketAddrV4>() else {
            return false;
        };
        let ip = relay.ip();
        addr.is_private()
            && (224..=239).contains(&addr.octets()[3])
            && self.relay == relay.to_string()
            && (self.relay == "127.0.0.1:27462"
                || relay.port() == 21776
                    && !ip.is_private()
                    && !ip.is_link_local()
                    && !ip.is_multicast()
                    && !ip.is_loopback()
                    && !ip.is_unspecified()
                    && !ip.is_broadcast())
            && !id.is_empty()
            && self.id == id
            && (3..=MAX).contains(&self.revision)
            && self.issued > 0
            && valid_key(&self.pin)
            && (1..=128).contains(&self.network.len())
            && self
                .network
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || matches!(x, b'-' | b'_' | b'.'))
            && (16..=512).contains(&self.authority.len())
            && self.authority.bytes().all(|x| x.is_ascii_graphic())
    }
    pub fn seal(&self, code: &str) -> io::Result<Vec<u8>> {
        let peer = keys(code)?;
        if !self.valid(&peer.id) {
            return Err(bad());
        }
        let secret = Zeroizing::new(random::<32>()?);
        let key = derived(*secret, peer.delivery, code)?;
        let mut sealed = x25519(*secret, X25519_BASEPOINT_BYTES).to_vec();
        let nonce = random::<12>()?;
        sealed.extend(nonce);
        let mut data = Zeroizing::new(encode(self)?);
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(code.as_bytes()),
            &mut *data,
        )
        .map_err(|_| bad())?;
        sealed.extend_from_slice(&data);
        Ok(sealed)
    }
    pub fn open(packet: &[u8], secret: [u8; 32], code: &str, t: i64) -> io::Result<Self> {
        let k = keys(code)?;
        if !(60..=2048).contains(&packet.len())
            || x25519(secret, X25519_BASEPOINT_BYTES) != k.delivery
        {
            return Err(bad());
        }
        let key = derived(secret, packet[..32].try_into().unwrap(), code)?;
        let mut data = Zeroizing::new(packet[44..].to_vec());
        let plaintext = key
            .open_in_place(
                Nonce::assume_unique_for_key(packet[32..44].try_into().unwrap()),
                Aad::from(code.as_bytes()),
                &mut data,
            )
            .map_err(|_| bad())?;
        let a: Self = decode(plaintext, 2048)?;
        if !a.valid(&k.id) || a.issued < t - 120 || a.issued > t + 5 {
            return Err(bad());
        }
        Ok(a)
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub host: String,
    pub mode: String,
    pub revision: u64,
    pub changed_at_ms: i64,
    pub code: String,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Decision {
    pub id: String,
    pub at_ms: i64,
    pub revision: u64,
    pub mode: String,
    pub browser_id: String,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    pub revision: u64,
    pub entries: Vec<Device>,
    pub changes: Vec<Decision>,
}
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.chars().count() <= 32
        && s.trim() == s
        && s.chars().all(|c| c.is_alphanumeric() || "-_ .".contains(c))
}
fn mode(m: &str) -> bool {
    matches!(m, "registered" | "enabled" | "paused" | "retired")
}
fn transition(old: &str, next: &str) -> bool {
    matches!(
        (old, next),
        ("", "registered")
            | ("registered" | "paused", "enabled" | "retired")
            | ("enabled", "paused" | "retired")
    )
}
impl Registry {
    pub fn load(path: &Path) -> io::Result<Self> {
        if path.symlink_metadata()?.permissions().mode() & 0o777 != 0o600 {
            return Err(bad());
        }
        let s: Self = file(path, 32768, true)?;
        s.check()?;
        Ok(s)
    }
    pub fn check(&self) -> io::Result<()> {
        if !(1..=MAX).contains(&self.revision)
            || self.entries.len() > 16
            || self.changes.len() != 64.min((self.revision - 1) as usize)
        {
            return Err(bad());
        }
        let mut ids = Set::new();
        let mut public = Set::new();
        let mut names = Set::new();
        let mut mac = false;
        for d in &self.entries {
            let k = keys(&d.code)?;
            if k.id != d.id
                || !ids.insert(&d.id)
                || !public.insert(k.report)
                || !public.insert(k.delivery)
                || !valid_name(&d.name)
                || !matches!(d.host.as_str(), "Mac" | "personal")
                || !(2..=self.revision).contains(&d.revision)
                || d.changed_at_ms <= 0
                || !mode(&d.mode)
            {
                return Err(bad());
            }
            if d.mode != "retired" {
                if !names.insert(d.name.to_lowercase()) || mac && d.host == "Mac" {
                    return Err(bad());
                }
                mac |= d.host == "Mac"
            }
        }
        let mut latest: Map<&String, &Decision> = Map::new();
        let mut previous = 0;
        for (i, e) in self.changes.iter().enumerate() {
            let old = latest.insert(&e.id, e);
            if !ids.contains(&e.id)
                || e.revision != self.revision - (self.changes.len() - 1 - i) as u64
                || !mode(&e.mode)
                || e.browser_id.len() != 22
                || e.at_ms <= 0
                || e.at_ms < previous
                || (old.is_some() || self.changes[0].revision == 2)
                    && !transition(old.map_or("", |c| &c.mode), &e.mode)
            {
                return Err(bad());
            }
            previous = e.at_ms
        }
        for d in &self.entries {
            if let Some(e) = latest.get(&d.id) {
                if e.mode != d.mode || e.at_ms != d.changed_at_ms || e.revision != d.revision {
                    return Err(bad());
                }
            } else if self
                .changes
                .first()
                .is_none_or(|c| d.revision >= c.revision)
            {
                return Err(bad());
            }
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PublicationReport {
    pub id: String,
    pub boot: String,
    pub at_ms: i64,
    pub revision: u64,
    pub state: String,
    pub generation: u64,
    pub digest: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub id: String,
    pub revision: u64,
    pub action: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub publication: String,
}
impl PublicationReport {
    pub fn valid(&self, boot: &str, t: i64) -> bool {
        self.boot == boot
            && boot.len() == 24
            && self.id.starts_with("F-")
            && self.id.len() == 22
            && (t - 20000..=t + 5000).contains(&self.at_ms)
            && self.revision <= MAX
            && self.generation <= MAX
            && match self.state.as_str() {
                "running" | "disconnected" => {
                    self.revision > 0 && self.generation > 0 && check_hex(&self.digest, 64)
                }
                "stopped" | "pending" | "fault" => self.generation == 0 && self.digest.is_empty(),
                _ => false,
            }
    }
}
