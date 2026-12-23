//! The only mapping from a registered target service to its transport.
//! One request per send. An ambiguous response never triggers a retry.
use crate::{
    network::interface::Snapshot,
    state_io::{Result, bad},
    support::{millis, unhex, valid_id},
};
use axum::{
    body::{Body, to_bytes},
    http::{Request, Uri},
};
use hyper::client::conn::http1::{self, SendRequest};
use hyper_util::rt::TokioIo;
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::VecDeque,
    fs,
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    net::{TcpStream, lookup_host},
    time::timeout,
};
use tokio_rustls::TlsConnector;
#[derive(Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub directory: PathBuf,
    pub network: String,
    pub generation: u64,
    pub identity: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Membership {
    pub node: String,
    pub hostname: String,
    pub trust_digest: String,
    pub request_id: String,
}
pub fn hostname(s: &str) -> bool {
    s.len() <= 253
        && s.split('.').all(|l| {
            valid_id(l)
                && l.len() <= 63
                && !l.contains('_')
                && !l.starts_with('-')
                && !l.ends_with('-')
        })
}
pub fn member(path: &Path, node: &str) -> Result<Membership> {
    let m: Membership = crate::state_io::decode(path)?;
    if node != m.node
        || !hostname(&m.hostname)
        || unhex::<32>(&m.trust_digest).is_err()
        || unhex::<16>(&m.request_id).is_err()
    {
        return Err(bad("invalid membership record"));
    }
    Ok(m)
}
#[derive(Clone, PartialEq, Eq)]
struct Route {
    ip: Option<IpAddr>,
    identity: Option<String>,
}
struct Idle {
    sender: SendRequest<Body>,
    route: Route,
    since: Instant,
}
pub struct Endpoint {
    pub host: String,
    pub(crate) trust_digest: String,
    authority: String,
    port: u16,
    server_name: ServerName<'static>,
    tls: TlsConnector,
    ip: Option<IpAddr>,
    source: String,
    node: String,
    member: Option<PathBuf>,
    pin: Option<Pin>,
    fresh: bool,
    idle: Mutex<Option<Idle>>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceConfig {
    pub endpoint: String,
    pub ca_file: PathBuf,
    #[serde(default)]
    pub private_ip: String,
    pub membership_file: Option<PathBuf>,
    pub network_binding: Option<Pin>,
    #[serde(default)]
    pub discard_idle_before_read: bool,
}
pub type Failure = (&'static str, &'static str);
const TRANSPORT: Failure = ("unreachable", "transport");
const IDENTITY: Failure = ("node_identity_error", "membership");
const TIMED_OUT: Failure = ("unreachable", "transport_timeout");
const SETUP_DELAY: Duration = Duration::from_millis(300);

// A local userspace forwarder can retain both sockets for several seconds
// after close. Budget forced-fresh loopback setups across targets, including
// extra handshakes. Pooled traffic, DNS, native paths and writes are separate.
const LOCAL_BURST: usize = 48;
const WINDOW: Duration = Duration::from_secs(1);
static LOCAL_SETUPS: Mutex<VecDeque<Instant>> = Mutex::new(VecDeque::new());

fn reserve(starts: &mut VecDeque<Instant>, now: Instant) -> Option<Duration> {
    while starts
        .front()
        .is_some_and(|t| now.duration_since(*t) >= WINDOW)
    {
        starts.pop_front();
    }
    if starts.len() >= LOCAL_BURST {
        return Some(WINDOW.saturating_sub(now.duration_since(starts[0])));
    }
    starts.push_back(now);
    None
}
impl Endpoint {
    pub fn register(source: &str, node: &str, c: ServiceConfig) -> Result<Self> {
        let uri: Uri = c.endpoint.parse().map_err(|_| bad("invalid endpoint"))?;
        let authority = uri
            .authority()
            .ok_or_else(|| bad("expected HTTPS origin"))?
            .to_string();
        if uri.scheme_str() != Some("https")
            || uri.path() != "/"
            || uri.query().is_some()
            || authority.contains('@')
            || c.endpoint.contains('#')
        {
            return Err(bad("expected HTTPS origin"));
        }
        let host = uri
            .host()
            .unwrap_or_default()
            .trim_matches(['[', ']'])
            .to_string();
        let server_name =
            ServerName::try_from(host.clone()).map_err(|_| bad("invalid TLS hostname"))?;
        let mut roots = RootCertStore::empty();
        let pem = fs::read(&c.ca_file)?;
        for cert in CertificateDer::pem_slice_iter(&pem) {
            roots
                .add(cert.map_err(|_| bad("invalid PEM"))?)
                .map_err(|_| bad("invalid root certificate"))?;
        }
        if roots.is_empty() {
            return Err(bad("no root certificate"));
        }
        #[allow(deprecated)] // Only the ring provider is enabled in this package.
        let tls = TlsConnector::from(Arc::new(
            ClientConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
                .with_safe_default_protocol_versions()
                .map_err(|_| bad("TLS protocol versions unavailable"))?
                .with_root_certificates(roots)
                .with_no_client_auth(),
        ));
        let ip = if c.private_ip.is_empty() {
            None
        } else {
            let ip = c
                .private_ip
                .parse::<IpAddr>()
                .map_err(|_| bad("invalid private_ip"))?;
            if !ip.is_loopback()
                && !match ip {
                    IpAddr::V4(v) => v.is_private(),
                    IpAddr::V6(v) => v.is_unique_local(),
                }
            {
                return Err(bad("expected private address"));
            }
            Some(ip)
        };
        if let Some(pin) = &c.network_binding
            && (pin.generation == 0
                || !pin.directory.is_absolute()
                || pin.identity.is_empty()
                || ip.is_some())
        {
            return Err(bad("invalid network binding or ambiguous route"));
        }
        Ok(Self {
            host,
            trust_digest: crate::support::sha(&pem),
            server_name,
            authority,
            port: uri.port_u16().unwrap_or(443),
            tls,
            ip,
            source: source.into(),
            node: node.into(),
            member: c.membership_file.filter(|p| !p.as_os_str().is_empty()),
            pin: c.network_binding,
            fresh: c.discard_idle_before_read,
            idle: Mutex::new(None),
        })
    }
    fn resolve(&self) -> Result<Route> {
        let enrollment = if let Some(path) = &self.member {
            Some(member(path, &self.node)?.request_id)
        } else {
            None
        };
        let Some(pin) = &self.pin else {
            return Ok(Route {
                ip: self.ip,
                identity: enrollment,
            });
        };
        let s = Snapshot::load(&pin.directory)?;
        let d = s
            .members
            .get(&self.node)
            .ok_or_else(|| bad("member not found"))?;
        if s.local != self.source
            || s.network != pin.network
            || d.generation != pin.generation
            || d.identity != pin.identity
            || d.until <= crate::now()
            || s.members[&self.source].until <= crate::now()
        {
            return Err(bad("membership changed"));
        }
        Ok(Route {
            ip: Some(d.address.into()),
            identity: Some(d.identity.clone()),
        })
    }
    pub fn joined(&self) -> bool {
        self.resolve().is_ok()
    }
    pub fn address(&self) -> Option<IpAddr> {
        self.resolve().ok()?.ip
    }
    pub fn identity(&self) -> Result<Option<String>> {
        Ok(self.resolve()?.identity)
    }
    async fn connect(&self, r: &Route) -> std::result::Result<SendRequest<Body>, Failure> {
        let stream = if let Some(ip) = r.ip {
            TcpStream::connect((ip, self.port)).await
        } else {
            let addrs = lookup_host((self.host.as_str(), self.port))
                .await
                .map_err(|_| ("unreachable", "name_resolution"))?
                .collect::<Vec<_>>();
            TcpStream::connect(addrs.as_slice()).await
        }
        .map_err(|_| TRANSPORT)?;
        let _ = stream.set_nodelay(true);
        let tls = self
            .tls
            .connect(self.server_name.clone(), stream)
            .await
            .map_err(|err| {
                if err
                    .get_ref()
                    .and_then(|e| e.downcast_ref::<rustls::Error>())
                    .is_some_and(|e| {
                        matches!(
                            e,
                            rustls::Error::InvalidCertificate(_)
                                | rustls::Error::NoCertificatesPresented
                        )
                    })
                {
                    ("node_identity_error", "tls_identity")
                } else {
                    TRANSPORT
                }
            })?;
        let (sender, connection) = http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|_| TRANSPORT)?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok(sender)
    }

    // EasyTier can report a usable route while a new TLS handshake stalls.
    // At most two additional handshakes, after 300 and 900 ms respectively,
    // use the same address during a stall. Only the selected channel ever gets
    // a token or request. Never reopen a failed identity check or hedge a write.
    async fn prepare_read(
        &self,
        route: &Route,
        deadline: i64,
    ) -> std::result::Result<SendRequest<Body>, Failure> {
        self.reserve_read(route, deadline).await?;
        let pair = self.with_backup(route, deadline, self.connect(route), SETUP_DELAY);
        self.with_backup(route, deadline, pair, SETUP_DELAY * 3)
            .await
    }

    async fn reserve_read(&self, route: &Route, deadline: i64) -> std::result::Result<(), Failure> {
        if self.fresh && route.ip.is_some_and(|ip| ip.is_loopback()) {
            loop {
                let pause = reserve(&mut LOCAL_SETUPS.lock().unwrap(), Instant::now());
                let Some(pause) = pause else { break };
                tokio::time::sleep(pause).await;
            }
        }
        if self.resolve().map_err(|_| IDENTITY)? != *route {
            return Err(IDENTITY);
        }
        if millis() >= deadline {
            return Err(TIMED_OUT);
        }
        Ok(())
    }

    async fn with_backup(
        &self,
        route: &Route,
        deadline: i64,
        first: impl Future<Output = std::result::Result<SendRequest<Body>, Failure>>,
        delay: Duration,
    ) -> std::result::Result<SendRequest<Body>, Failure> {
        tokio::pin!(first);
        tokio::select! {
            biased;
            result = &mut first => return result,
            _ = tokio::time::sleep(delay) => {}
        }
        let second = async {
            self.reserve_read(route, deadline).await?;
            self.connect(route).await
        };
        tokio::pin!(second);
        tokio::select! {
            biased;
            result = &mut first => match result {
                Err(TRANSPORT) => second.await,
                other => other,
            },
            result = &mut second => match result {
                Err(TRANSPORT) => first.await,
                other => other,
            },
        }
    }

    pub async fn request(
        &self,
        path: &str,
        id: &str,
        token: &str,
        deadline: i64,
        data: Option<Vec<u8>>,
    ) -> std::result::Result<(u16, Value), Failure> {
        let wait = Duration::from_millis(deadline.saturating_sub(millis()).max(0) as u64);
        if wait.is_zero() {
            return Err(TIMED_OUT);
        }
        timeout(wait, async {
            let route = self.resolve().map_err(|_| IDENTITY)?;
            let existing = self.idle.lock().unwrap().take().filter(|i| {
                !self.fresh
                    && i.route == route
                    && i.since.elapsed() < Duration::from_secs(30)
                    && i.sender.is_ready()
            });
            let mut sender = match existing {
                Some(i) => i.sender,
                None if data.is_none() && route.ip.is_some() => {
                    self.prepare_read(&route, deadline).await?
                }
                None => self.connect(&route).await?,
            };
            let mut builder = Request::builder()
                .uri(path)
                .header("host", &self.authority)
                .header("authorization", format!("Bearer {token}"))
                .header("x-request-id", id)
                .header("x-clusterpilot-deadline-ms", deadline);
            // The no-idle mode must close both ends of the forwarding stream.
            // Merely dropping the HTTP sender can leave the relay waiting on
            // the target's keep-alive timer under a burst of fresh reads.
            if self.fresh {
                builder = builder.header("connection", "close");
            }
            if data.is_some() {
                builder = builder
                    .method("POST")
                    .header("content-type", "application/json");
            }
            let req = builder
                .body(data.map(Body::from).unwrap_or_else(Body::empty))
                .map_err(|_| TRANSPORT)?;
            if self.resolve().map_err(|_| IDENTITY)? != route {
                return Err(IDENTITY);
            }
            if millis() >= deadline {
                return Err(TIMED_OUT);
            }
            let response = sender.send_request(req).await.map_err(|_| TRANSPORT)?;
            let code = response.status().as_u16();
            let data = to_bytes(
                Body::new(response.into_body()),
                if path == "/v1/services" { 264192 } else { 4096 },
            )
            .await
            .map_err(|_| ("unreachable", "incomplete_response"))?;
            if self.resolve().map_err(|_| IDENTITY)? != route {
                return Err(IDENTITY);
            }
            if !self.fresh {
                *self.idle.lock().unwrap() = Some(Idle {
                    sender,
                    route,
                    since: Instant::now(),
                });
            }
            Ok((code, serde_json::from_slice(&data).unwrap_or_default()))
        })
        .await
        .unwrap_or(Err(TIMED_OUT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_budget_is_bounded_and_expires_at_the_exact_boundary() {
        let mut starts = VecDeque::new();
        let now = Instant::now();
        for _ in 0..LOCAL_BURST {
            assert_eq!(reserve(&mut starts, now), None);
        }
        assert_eq!(reserve(&mut starts, now), Some(WINDOW));
        assert_eq!(reserve(&mut starts, now + WINDOW / 2), Some(WINDOW / 2));
        assert_eq!(starts.len(), LOCAL_BURST);
        assert_eq!(reserve(&mut starts, now + WINDOW), None);
        assert_eq!(starts.len(), 1);
    }
}
