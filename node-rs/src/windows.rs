//! A can confirm or withdraw an existing low-risk grant. A signed confirmation
//! cannot add a caller, grant an action, change the policy, or renew itself.
use super::{AppliedPolicy, Caller, Identity, Service, deadline, invalid, single, valid_hex};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const DOMAIN: &[u8] = b"clusterpilot-read-window-v1\0";
const LIMIT: i64 = 7 * 86_400;
const UNAVAILABLE: deadline::Failure = (StatusCode::SERVICE_UNAVAILABLE, "read_window_unavailable");
const CLOCK: deadline::Failure = (StatusCode::SERVICE_UNAVAILABLE, "clock_uncertain");
const INVALID: deadline::Failure = (StatusCode::BAD_REQUEST, "invalid_read_window");
const EXPIRED: deadline::Failure = (StatusCode::FORBIDDEN, "read_window_expired");
const WITHDRAWN: deadline::Failure = (StatusCode::FORBIDDEN, "read_window_withdrawn");
const MISSING: deadline::Failure = (StatusCode::FORBIDDEN, "read_window_missing");
const CONFLICT: deadline::Failure = (StatusCode::CONFLICT, "read_window_conflict");

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct Grant {
    node: String,
    version: u64,
    source: String,
    agent: String,
    read_hostname: bool,
    read_resources: bool,
    issued_unix: i64,
    expires_unix: i64, // zero permanently withdraws this policy version
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    grant: Grant,
    signature: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    observed_unix: i64,
    grants: BTreeMap<String, Signed>,
}

struct Locked {
    policy: AppliedPolicy,
    failed: bool,
}

pub struct Store {
    path: PathBuf,
    state: Mutex<Locked>,
    start: Instant,
    start_unix: i64,
}

pub(super) fn controller(c: &Caller) -> bool {
    c.source == "A" && c.agent == "controller"
}

pub fn validate(identities: &[Identity]) -> io::Result<()> {
    for i in identities {
        let c = &i.caller;
        let Some(k) = &c.read_window_key else {
            continue;
        };
        let extra = !c.read_projects.is_empty();
        #[cfg(feature = "preview-jobs")]
        let extra = extra || c.preview_submit || c.preview_read;
        #[cfg(feature = "lab-tasks")]
        let extra = extra || c.lab_submit || c.lab_read;
        if extra
            || c.source == "A"
            || !(c.read_hostname || c.read_resources)
            || !c.require_deadline
            || !identities.iter().any(|other| controller(&other.caller))
            || !STANDARD.decode(k).is_ok_and(|v| v.len() == 32)
        {
            return Err(invalid(
                "read windows require a management channel and deadline-bound peer reads only",
            ));
        }
    }
    Ok(())
}

impl Grant {
    fn key(&self) -> String {
        format!("{}/{}", self.source, self.agent)
    }

    fn message(&self) -> io::Result<Vec<u8>> {
        let mut bytes = DOMAIN.to_vec();
        serde_json::to_writer(&mut bytes, self)?;
        Ok(bytes)
    }

    fn bounded(&self) -> bool {
        self.issued_unix > 0
            && (self.expires_unix == 0
                || (self.expires_unix > self.issued_unix
                    && self.expires_unix.saturating_sub(self.issued_unix) <= LIMIT))
    }

    fn allowed_until(&self, c: &Caller) -> i64 {
        self.expires_unix.min(c.expires_unix.unwrap_or(i64::MAX))
    }
}

impl Signed {
    fn verify<'a>(
        &self,
        node: &str,
        version: u64,
        identities: &'a [Identity],
    ) -> Option<&'a Caller> {
        let g = &self.grant;
        if !g.bounded() || g.node != node || g.version != version {
            return None;
        }
        let c = &identities
            .iter()
            .find(|i| i.caller.source == g.source && i.caller.agent == g.agent)?
            .caller;
        if g.read_hostname != c.read_hostname || g.read_resources != c.read_resources {
            return None;
        }
        let key = STANDARD.decode(c.read_window_key.as_ref()?).ok()?;
        let sig = STANDARD.decode(&self.signature).ok()?;
        UnparsedPublicKey::new(&ED25519, key)
            .verify(&g.message().ok()?, &sig)
            .ok()?;
        Some(c)
    }
}

impl Saved {
    fn apply(&mut self, update: &Signed, now: i64) -> Result<(), deadline::Failure> {
        let g = &update.grant;
        if now < self.observed_unix || g.issued_unix > now {
            return Err(CLOCK);
        }
        if g.expires_unix != 0 && g.expires_unix <= now {
            return Err(EXPIRED);
        }
        let key = g.key();
        if let Some(old) = self.grants.get(&key) {
            if old == update {
                return Ok(());
            }
            if old.grant.expires_unix == 0 && g.expires_unix != 0 {
                return Err(WITHDRAWN);
            }
            if g.issued_unix <= old.grant.issued_unix {
                return Err(CONFLICT);
            }
        }
        self.grants.insert(key, update.clone());
        Ok(())
    }
    fn check(&self, c: &Caller, now: i64) -> Result<i64, deadline::Failure> {
        let g = &self
            .grants
            .get(&format!("{}/{}", c.source, c.agent))
            .ok_or(MISSING)?
            .grant;
        if now < self.observed_unix || now < g.issued_unix {
            return Err(CLOCK);
        }
        if g.expires_unix == 0 {
            return Err(WITHDRAWN);
        }
        let end = g.allowed_until(c);
        if now >= end {
            return Err(EXPIRED);
        }
        Ok(end)
    }
}

impl Store {
    pub fn open(
        path: PathBuf,
        policy: AppliedPolicy,
        identities: &[Identity],
    ) -> io::Result<Option<Self>> {
        let Some(saved) = &policy.windows else {
            return Ok(None);
        };
        for (key, update) in &saved.grants {
            if update.grant.key() != *key
                || saved.observed_unix < update.grant.issued_unix
                || update
                    .verify(&policy.node, policy.version, identities)
                    .is_none()
            {
                return Err(invalid("invalid saved read window"));
            }
        }
        Ok(Some(Self {
            path,
            state: Mutex::new(Locked {
                policy,
                failed: false,
            }),
            start: Instant::now(),
            start_unix: OffsetDateTime::now_utc().unix_timestamp(),
        }))
    }

    // Re-evaluate under the same lock as updates and durably advance observed time,
    // including on expiry. A failed sync must never expose an uncommitted renewal.
    fn access(&self, c: &Caller, update: Option<&Signed>) -> Result<i64, deadline::Failure> {
        let mut locked = self.state.lock().map_err(|_| UNAVAILABLE)?;
        if locked.failed {
            return Err(UNAVAILABLE);
        }
        let saved = locked.policy.windows.as_mut().ok_or(UNAVAILABLE)?;
        let now = OffsetDateTime::now_utc().unix_timestamp();
        if now < saved.observed_unix
            || now + 2 < self.start_unix + self.start.elapsed().as_secs() as i64
        {
            return Err(CLOCK);
        }
        if let Some(signed) = update {
            saved.apply(signed, now)?;
        }
        let result = saved.check(c, now);
        if update.is_some() || saved.observed_unix < now {
            saved.observed_unix = now;
            if locked.policy.save(&self.path).is_err() {
                locked.failed = true;
                return Err(UNAVAILABLE);
            }
        }
        if update.is_some_and(|u| u.grant.expires_unix == 0) {
            return Ok(0);
        }
        let end = result?;
        if OffsetDateTime::now_utc().unix_timestamp() >= end {
            return Err(EXPIRED);
        }
        Ok(end)
    }
}

impl Service {
    pub fn authorize_read(
        &self,
        c: &Caller,
        headers: &HeaderMap,
        entry: &mut Value,
    ) -> Result<(), deadline::Failure> {
        let now_ms = || (OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64;
        if let Ok(ms) = deadline::parse(headers, now_ms()) {
            entry["deadline_ms"] = json!(ms);
        }
        deadline::read(headers, now_ms(), c.require_deadline)?;
        if c.read_window_key.is_some() {
            let end = self.windows.as_ref().ok_or(UNAVAILABLE)?.access(c, None)?;
            entry["read_until_unix"] = json!(end);
            deadline::read(headers, now_ms(), true)?;
        }
        Ok(())
    }

    fn confirm(&self, headers: &HeaderMap, signed: &Signed) -> (StatusCode, Value) {
        let id = single(headers, "x-request-id")
            .filter(|s| valid_hex(s, 32))
            .unwrap_or("");
        let now = OffsetDateTime::now_utc();
        let mut entry = json!({"request_id":id, "at":now.format(&Rfc3339).expect("UTC timestamp"),
            "action":"read_window","node":self.node,"version":self.version});
        let result = (|| {
            let c = self
                .identify(headers)
                .ok_or((StatusCode::UNAUTHORIZED, "unauthenticated"))?;
            entry["source"] = json!(c.source);
            entry["agent"] = json!(c.agent);
            if !controller(c) || c.expires_unix.is_some_and(|t| t <= now.unix_timestamp()) {
                return Err((StatusCode::FORBIDDEN, "forbidden"));
            }
            if id.is_empty() {
                return Err((StatusCode::BAD_REQUEST, "invalid_request_id"));
            }
            deadline::read(
                headers,
                (now.unix_timestamp_nanos() / 1_000_000) as i64,
                true,
            )?;
            let subject = signed
                .verify(&self.node, self.version, &self.identities)
                .ok_or(INVALID)?;
            entry["grant"] = json!(signed.grant);
            self.windows
                .as_ref()
                .ok_or(UNAVAILABLE)?
                .access(subject, Some(signed))
        })();
        let (status, body) = match result {
            Ok(end) => {
                entry["result"] = json!("ok");
                entry["read_until_unix"] = json!(end);
                (
                    StatusCode::OK,
                    json!({"request_id":id,"grant":signed.grant,"read_until_unix":end}),
                )
            }
            Err((status, reason)) => {
                entry["result"] = json!(reason);
                (status, json!({"request_id":id,"error":reason}))
            }
        };
        if self.record(entry).is_err() {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"request_id":id,"error":"audit_unavailable"}),
            );
        }
        (status, body)
    }
}

pub async fn receive(
    State(service): State<Arc<Service>>,
    headers: HeaderMap,
    Json(signed): Json<Signed>,
) -> Response {
    let (status, body) = tokio::task::spawn_blocking(move || service.confirm(&headers, &signed))
        .await
        .unwrap_or_else(|_| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"error":"read_window_unavailable"}),
            )
        });
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caller() -> Caller {
        serde_json::from_value(json!({"source":"B","agent":"observer","token_file":"test",
            "read_hostname":true,"require_deadline":true}))
        .unwrap()
    }
    fn update(start: i64, end: i64) -> Signed {
        Signed {
            grant: Grant {
                source: "B".into(),
                agent: "observer".into(),
                node: "C".into(),
                version: 3,
                read_hostname: true,
                read_resources: false,
                issued_unix: start,
                expires_unix: end,
            },
            signature: "test".into(),
        }
    }

    #[test]
    fn seven_days_exclusive_with_earlier_expiry_and_persisted_clock_floor() {
        let start = 1_800_000_000;
        let end = start + 604_800;
        let mut saved = Saved::default();
        let mut c = caller();
        assert_eq!(saved.check(&c, start), Err(MISSING));
        for (from, until) in [
            (0, end),
            (start, end + 1),
            (start, i64::MAX),
            (i64::MIN, i64::MAX),
            (start, start),
        ] {
            assert!(!update(from, until).grant.bounded());
        }
        let g = update(start, end);
        assert!(g.grant.bounded());
        assert_eq!(saved.apply(&g, start - 1), Err(CLOCK));
        saved.apply(&g, start).unwrap();
        saved.observed_unix = start + 2;
        let saved: Saved = serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(saved.check(&c, start + 1), Err(CLOCK));
        assert_eq!(saved.check(&c, end - 1), Ok(end));
        assert_eq!(saved.check(&c, end), Err(EXPIRED));
        c.expires_unix = Some(start + 300);
        assert_eq!(saved.check(&c, start + 299), Ok(start + 300));
        assert_eq!(saved.check(&c, start + 300), Err(EXPIRED));
    }

    #[test]
    fn independent_newer_grants_cannot_reactivate_a_withdrawal() {
        let mut saved = Saved::default();
        let first = update(100, 900);
        saved.apply(&first, 101).unwrap();
        saved.apply(&first, 201).unwrap();
        assert_eq!(saved.apply(&update(99, 800), 201), Err(CONFLICT));
        assert_eq!(saved.apply(&update(100, 901), 201), Err(CONFLICT));
        saved.apply(&update(101, 0), 201).unwrap();
        assert_eq!(saved.check(&caller(), 202), Err(WITHDRAWN));
        assert_eq!(saved.apply(&update(102, 900), 202), Err(WITHDRAWN));
    }
}
