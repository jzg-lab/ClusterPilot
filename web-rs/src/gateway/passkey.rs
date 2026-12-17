//! The existing account handle is 32 opaque bytes. Use WebauthnCore's byte
//! interface so old credentials continue to identify the same account. Keep
//! the raw COSE public key for v1 readers, with no parallel credential store.
use super::owner::Error;
use super::{owner::*, sha};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde_cbor_2::Value as Cbor;
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime as Time};
use webauthn_rs_core::{WebauthnCore, proto::*};
pub const LIFE: i64 = 120;
enum Challenge {
    Register(RegistrationState),
    Login(AuthenticationState),
}
pub struct Pending {
    start: Time,
    account: Option<Hash>,
    remember: bool,
    challenge: Challenge,
}
pub fn authenticator(rp: &str, origin: &str) -> Result<WebauthnCore> {
    let url = reqwest::Url::parse(origin).map_err(|_| Error::Save)?;
    if url.domain() != Some(rp)
        || url.scheme() != "https"
        || url.origin().ascii_serialization() != origin
    {
        return Err(Error::Save);
    }
    Ok(WebauthnCore::new_unsafe_experts_only(
        "ClusterPilot",
        rp,
        vec![url],
        std::time::Duration::from_secs(LIFE as u64),
        Some(false),
        Some(false),
    ))
}
fn decode(v: &Value) -> Result<Vec<u8>> {
    STANDARD
        .decode(v.as_str().ok_or(Error::Save)?)
        .map_err(|_| Error::Save)
}
pub fn from_disk(v: &Value) -> Result<Credential> {
    let id = decode(&v["id"])?;
    let key: Cbor = serde_cbor_2::from_slice(&decode(&v["publicKey"])?).map_err(|_| Error::Save)?;
    let flags = &v["flags"];
    let auth = &v["authenticator"];
    if id.is_empty()
        || id.len() > 1023
        || auth["cloneWarning"] == true
        || flags["userVerified"] != true
    {
        return Err(Error::Save);
    }
    let counter = match auth.get("signCount") {
        Some(v) => v
            .as_u64()
            .and_then(|n| n.try_into().ok())
            .ok_or(Error::Save)?,
        None => 0,
    };
    Ok(Credential {
        cred_id: id,
        cred: COSEKey::try_from(&key).map_err(|_| Error::Save)?,
        counter,
        transports: None,
        user_verified: true,
        backup_eligible: flags["backupEligible"] == true,
        backup_state: flags["backupState"] == true,
        registration_policy: UserVerificationPolicy::Required,
        extensions: Default::default(),
        attestation: Default::default(),
        attestation_format: AttestationFormat::None,
    })
}
// Read only the public key from the already verified attestation. Reject
// differences between the persisted representation and the verified key.
fn to_disk(c: &Credential, v: &Value) -> Result<Value> {
    let raw = URL_SAFE_NO_PAD
        .decode(
            v["response"]["attestationObject"]
                .as_str()
                .ok_or(Error::Denied)?,
        )
        .map_err(|_| Error::Denied)?;
    let Cbor::Map(obj) = serde_cbor_2::from_slice(&raw).map_err(|_| Error::Denied)? else {
        return Err(Error::Denied);
    };
    let Some(Cbor::Bytes(data)) = obj.get(&Cbor::Text("authData".into())) else {
        return Err(Error::Denied);
    };
    let start = 55 + c.cred_id.len();
    if data.len() <= start
        || data[37 + 16..55] != (c.cred_id.len() as u16).to_be_bytes()
        || data[55..start] != c.cred_id
        || !c.user_verified
    {
        return Err(Error::Denied);
    }
    let mut keys = serde_cbor_2::Deserializer::from_slice(&data[start..]).into_iter::<Cbor>();
    let key = keys
        .next()
        .ok_or(Error::Denied)?
        .map_err(|_| Error::Denied)?;
    let cose = serde_cbor_2::to_vec(&key).map_err(|_| Error::Save)?;
    let record = json!({"id":STANDARD.encode(&c.cred_id),"publicKey":STANDARD.encode(cose),"attestationType":"none","attestationFormat":c.attestation_format,"flags":{"userPresent":true,"userVerified":true,"backupEligible":c.backup_eligible,"backupState":c.backup_state},"authenticator":{"signCount":c.counter,"AAGUID":STANDARD.encode(&data[37..53])},"attestation":{},"transport":c.transports});
    if json!(from_disk(&record)?.cred) != json!(c.cred) {
        return Err(Error::Denied);
    }
    Ok(record)
}
impl Sessions {
    pub fn begin(
        &mut self,
        login: &str,
        old: &str,
        register: bool,
        remember: bool,
        now: Time,
    ) -> Result<(Value, String)> {
        let account = self.lookup(login, now).map(|s| s.digest);
        if register {
            self.verified(login, now)?;
            if self.state.keys.len() >= MAX_KEYS {
                return Err(Error::Full);
            }
        }
        self.pending.remove(&sha(old.as_bytes()));
        self.pending
            .retain(|_, p| now >= p.start && now - p.start < Duration::seconds(LIFE));
        if self.pending.len() >= 256 {
            return Err(Error::Limited);
        }
        let (options, challenge) = if register {
            let excluded = self
                .state
                .keys
                .iter()
                .map(|k| decode(&k.credential["id"]))
                .collect::<Result<Vec<_>>>()?;
            let handle = STANDARD
                .decode(&self.state.handle)
                .map_err(|_| Error::Save)?;
            let builder = self
                .auth
                .new_challenge_register_builder(&handle, "ClusterPilot", "ClusterPilot 所有者")
                .map_err(|_| Error::Save)?
                .require_resident_key(true)
                .user_verification_policy(UserVerificationPolicy::Required)
                .attestation(AttestationConveyancePreference::None)
                .exclude_credentials(Some(excluded))
                .reject_synchronised_authenticators(false);
            let (opts, session) = self
                .auth
                .generate_challenge_register(builder)
                .map_err(|_| Error::Save)?;
            let mut opts = json!(opts);
            opts["publicKey"]["extensions"] = json!({"credProps":true});
            (opts, Challenge::Register(session))
        } else {
            let b = self
                .auth
                .new_challenge_authenticate_builder(vec![], Some(UserVerificationPolicy::Required))
                .map_err(|_| Error::Save)?
                .allow_backup_eligible_upgrade(false);
            let (opts, session) = self
                .auth
                .generate_challenge_authenticate(b)
                .map_err(|_| Error::Save)?;
            (json!(opts), Challenge::Login(session))
        };
        let flow = id::<32>()?;
        self.pending.insert(
            sha(flow.as_bytes()),
            Pending {
                account,
                remember,
                start: now,
                challenge,
            },
        );
        Ok((options, flow))
    }
    pub fn finish(
        &mut self,
        login: &str,
        flow: &str,
        name: &str,
        register: bool,
        raw: &[u8],
        now: Time,
    ) -> Result<Option<(String, bool)>> {
        let p = self
            .pending
            .remove(&sha(flow.as_bytes()))
            .ok_or(Error::Denied)?;
        if now < p.start
            || now - p.start >= Duration::seconds(LIFE)
            || self.lookup(login, now).map(|s| s.digest) != p.account
        {
            return Err(Error::Denied);
        }
        let mut next = self.state.active(now);
        let v: Value = serde_json::from_slice(raw).map_err(|_| Error::Denied)?;
        if v["type"] != "public-key" || v["rawId"] != v["id"] {
            return Err(Error::Denied);
        }
        match p.challenge {
            Challenge::Register(state) if register => {
                self.verified(login, now)?;
                if next.keys.len() >= MAX_KEYS {
                    return Err(Error::Full);
                }
                if v["clientExtensionResults"]["credProps"]["rk"] == false {
                    return Err(Error::Denied);
                }
                let cred: RegisterPublicKeyCredential =
                    serde_json::from_slice(raw).map_err(|_| Error::Denied)?;
                let c = self
                    .auth
                    .register_credential(&cred, &state, None)
                    .map_err(|_| Error::Denied)?;
                if c.cred_id != cred.raw_id
                    || next
                        .keys
                        .iter()
                        .any(|k| k.credential["id"] == STANDARD.encode(&c.cred_id))
                {
                    return Err(Error::Denied);
                }
                next.keys.push(Key {
                    label: Entry::new(name, now)?,
                    credential: to_disk(&c, &v)?,
                });
                self.commit(next)?;
                Ok(None)
            }
            Challenge::Login(state) if !register => {
                let response: PublicKeyCredential =
                    serde_json::from_slice(raw).map_err(|_| Error::Denied)?;
                if STANDARD.encode(response.get_user_unique_id().ok_or(Error::Denied)?)
                    != next.handle
                {
                    return Err(Error::Denied);
                }
                let key_id = STANDARD.encode(response.get_credential_id());
                let key = next
                    .keys
                    .iter_mut()
                    .find(|k| k.credential["id"] == key_id)
                    .ok_or(Error::Denied)?;
                let c = from_disk(&key.credential)?;
                let result = self
                    .auth
                    .authenticate_single_credential(&response, &state, &c)
                    .map_err(|_| Error::Denied)?;
                if !result.user_verified()
                    || result.backup_eligible() != c.backup_eligible
                    || ((result.counter() > 0 || c.counter > 0) && result.counter() <= c.counter)
                {
                    return Err(Error::Denied);
                }
                key.credential["authenticator"]["signCount"] = json!(result.counter());
                key.credential["flags"]["backupState"] = json!(result.backup_state());
                let id = key.label.id.clone();
                let token = self.start(
                    next,
                    Login {
                        previous: login,
                        name,
                        remember: p.remember,
                    },
                    id,
                    now,
                )?;
                Ok(Some((token, p.remember)))
            }
            _ => Err(Error::Denied),
        }
    }
}
