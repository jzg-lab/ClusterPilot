//! Short-lived, transport-independent enrollment. The candidate signs the
//! complete request so that even address, lease and timing cannot be changed
//! in transit. The manager still has to approve the resulting plan.
use super::*;
use ring::rand::{SecureRandom, SystemRandom};

const WINDOW: i64 = 600;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Application {
    network: String,
    root: String,
    device: Device,
    nonce: String,
    issued_unix: i64,
    expires_unix: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signed {
    request: Application,
    signature: String,
}

impl Signed {
    fn new(store: &Store, spec: Enrollment, now: i64) -> Result<Self> {
        if store.current().is_some() {
            return Err(bad("already registered, use status"));
        }
        let mut random = [0u8; 32];
        SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| bad("randomness unavailable"))?;
        let request = Application {
            network: store.trust.network.clone(),
            root: store.trust.root.clone(),
            device: spec.request(store)?,
            nonce: STANDARD.encode(random),
            issued_unix: now,
            expires_unix: now + WINDOW,
        };
        let signature = store.local.sign("pairing", &request)?;
        Ok(Self { request, signature })
    }

    fn fingerprint(&self) -> Result<String> {
        digest("pairing-check", self)
    }

    fn validate(&self, s: &Store, expected: &str, now: i64) -> Result<()> {
        let r = &self.request;
        if r.network != s.trust.network
            || r.root != s.trust.root
            || key(&r.nonce).is_err()
            || self.fingerprint()? != expected
            || r.expires_unix.checked_sub(r.issued_unix) != Some(WINDOW)
            || r.issued_unix > now
            || r.expires_unix <= now
        {
            return Err(bad("wrong network, fingerprint or expired pairing"));
        }
        verify(&r.device.public, "pairing", r, &self.signature)
    }
}

pub(super) fn request(dir: &Path, spec: &Path) -> Result<Value> {
    let s = Store::open(dir)?;
    let signed = Signed::new(&s, decode(spec)?, crate::now())?;
    Ok(json!({"fingerprint":signed.fingerprint()?, "envelope":signed}))
}

pub(super) fn inspect(dir: &Path, path: &Path, expected: &str) -> Result<Value> {
    let s = Store::open(dir)?;
    let p = s.participant()?;
    if !p.manager(&s.local.id) {
        return Err(bad("a current manager must review pairing"));
    }
    let application: Signed = decode(path)?;
    application.validate(&s, expected, crate::now())?;
    let d = &application.request.device;
    Ok(
        json!({"state":"review", "network":p.network,"device":d.id,"site":d.domain,
        "generation":d.incarnation,"address":d.ipv4,"sync":d.sync,
        "paired":p.get(&d.id)==Some(d), "fingerprint":expected,
        "expires_unix":application.request.expires_unix,
        "credential_expires_unix":d.credential.as_ref().map(|m|m.expiry_unix)}),
    )
}

pub(super) async fn admit(dir: &Path, path: &Path, expected: &str) -> Result<Value> {
    let request: Signed = decode(path)?;
    let (draft, hash) = {
        let s = Store::open(dir)?;
        let now = crate::now();
        let p = s.participant()?;
        if !p.manager(&s.local.id) {
            return Err(bad("a current manager must approve pairing"));
        }
        request.validate(&s, expected, now)?;
        let d = request.request.device;
        if let Some(prior) = p.get(&d.id) {
            if prior != &d {
                return Err(bad("device ID already taken"));
            }
            let mut status = s.status()?;
            status["outcome"] = json!("already_committed");
            return Ok(status);
        }
        let me = p.device(&s.local.id)?;
        if d.credential
            .as_ref()
            .is_none_or(|m| m.expiry_unix > now + 365 * 86400)
            || (d.sync.ip() != &d.ipv4
                && !(me.sync.ip().is_loopback() && d.sync.ip().is_loopback()))
            || d.sync.port() < 1024
            || d.ipv4.octets()[..3] != me.ipv4.octets()[..3]
            || matches!(d.ipv4.octets()[3], 0 | 255)
        {
            return Err(bad(
                "pairing requires a member credential and same private /24",
            ));
        }
        let mut next = p.clone();
        next.previous = p.digest()?;
        next.version += 1;
        next.issued_unix = now;
        next.devices.push(d);
        let hash = validate(&s, &next, None)?;
        (next, hash)
    };
    propose(dir, Proposal::Reviewed(Box::new(draft), hash, None)).await
}

pub(super) fn accept(dir: &Path, path: &Path, expected: &str, application: &Path) -> Result<Value> {
    let mut s = Store::open(dir)?;
    let request: Signed = decode(application)?;
    let history: Vec<Decision> = decode(path)?;
    let p = history
        .last()
        .ok_or_else(|| bad("empty network history"))?
        .plan();
    let me = p.device(&s.local.id)?;
    if me != &request.request.device || p.digest()? != expected {
        return Err(bad("approval differs from this installation request"));
    }
    // The approval must have been made within the pairing window. A delayed
    // reply may be collected later with an independently confirmed head.
    let first = history
        .iter()
        .find(|item| item.plan().get(&me.id) == Some(me))
        .ok_or_else(|| bad("missing admission"))?;
    request.validate(&s, &request.fingerprint()?, first.plan().issued_unix)?;
    p.live(crate::now())?;
    if me
        .credential
        .as_ref()
        .is_none_or(|m| m.expiry_unix <= crate::now())
    {
        return Err(bad("member grant expired"));
    }
    install_history(&mut s, history, expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pairing_binds_network_address_lease_fingerprint_and_lifetime() {
        let f = super::super::tests::Fixture::new();
        let path = f.owner.path.parent().unwrap().join("joining");
        store::create(&path, "lab", Some(("guest", &f.owner.trust.root))).unwrap();
        let s = Store::open(&path).unwrap();
        let mut signed = Signed::new(
            &s,
            Enrollment {
                incarnation: 1,
                domain: "newSite".into(),
                ipv4: "10.10.1.44".parse().unwrap(),
                sync: "10.10.1.44:7412".parse().unwrap(),
                credential: None,
            },
            2000,
        )
        .unwrap();
        let mark = signed.fingerprint().unwrap();
        assert!(signed.validate(&f.owner, &mark, 2000).is_ok());
        for when in [1999, 2600, 2601] {
            assert!(signed.validate(&f.owner, &mark, when).is_err());
        }
        assert!(signed.validate(&s, "wrong", 2001).is_err());
        signed.request.device.sync.set_port(9999);
        assert!(
            signed
                .validate(&s, &signed.fingerprint().unwrap(), 2000)
                .is_err()
        );
        signed.request.expires_unix = i64::MAX;
        assert!(
            signed
                .validate(&s, &signed.fingerprint().unwrap(), 2000)
                .is_err()
        );
    }
}
