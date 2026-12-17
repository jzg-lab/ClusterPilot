//! Dedicated peer listener for the node's existing HTTPS read handlers.
//! Only this acceptor can construct a proof. There is no TCP port between
//! checking the device and checking the application identity.
use super::*;
use axum::{Extension, Router};
use axum_server::{
    accept::Accept,
    tls_rustls::{RustlsAcceptor, RustlsConfig},
};
use serde::Serialize;
use std::{net::SocketAddr, pin::Pin};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, copy_bidirectional, duplex};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceReads {
    pub source: String,
    listen: u16,
    directory: PathBuf,
    network: String,
    authority: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
}

impl DeviceReads {
    pub fn validate(&self, target: &str, management: SocketAddr) -> Result<()> {
        if !id(&self.source)
            || !id(target)
            || !id(&self.network)
            || self.source == target
            || self.source == "A"
            || !self.directory.is_absolute()
            || self.directory.to_str().is_none()
            || self.listen < 1024
            || (management.port() == self.listen) != self.shared
            || (self.shared && !permitted(management))
        {
            return Err(bad("invalid protected read endpoint"));
        }
        key(&self.authority)?;
        Ok(())
    }

    fn gate(self, target: String, reads: Router) -> Gate {
        let dir = self.directory;
        let profile = Arc::new(Profile {
            client: false,
            route: Route {
                source: self.source,
                target,
                service: "node-read-v1".to_owned(),
            },
            pin: Some((self.network, self.authority)),
            listen: self.listen,
            upstream: 0, // in-process only, never passed to connect()
            shared_target: None,
        });
        let (tx, rx) = watch::channel(None);
        tokio::spawn(observe(dir.clone(), profile.clone(), tx));
        Gate {
            dir,
            profile,
            rx,
            reads,
            shared: self.shared,
            slots: Arc::new(Semaphore::new(MAX_ACTIVE)),
        }
    }

    pub fn store(&self) -> DeviceStore {
        DeviceStore {
            directory: self.directory.clone(),
            network: self.network.clone(),
            authority: self.authority.clone(),
        }
    }

    pub async fn serve_shared(
        self,
        target: String,
        tls: RustlsConfig,
        listener: std::net::TcpListener,
        management: Router,
        reads: Router,
    ) -> Result<()> {
        if !self.shared || listener.local_addr()?.port() != self.listen {
            return Err(bad("expected shared device listener"));
        }
        let acceptor = RustlsAcceptor::new(tls).acceptor(self.gate(target, reads));
        axum_server::from_tcp(listener)
            .acceptor(acceptor)
            .serve(management.into_make_service())
            .await
    }

    /// The management endpoint stays independent of a broken device store.
    pub async fn serve(self, target: String, tls: RustlsConfig, app: Router) {
        let listen = self.listen;
        let gate = self.gate(target, app.clone());
        loop {
            if let Ok(listener) = std::net::TcpListener::bind(local(listen)) {
                let acceptor = RustlsAcceptor::new(tls.clone()).acceptor(gate.clone());
                let _ = axum_server::from_tcp(listener)
                    .acceptor(acceptor)
                    .serve(app.clone().into_make_service())
                    .await;
            }
            eprintln!("device read listener unavailable");
            sleep(Duration::from_secs(5)).await;
        }
    }
}

#[derive(Clone)]
struct Gate {
    reads: Router,
    shared: bool,
    dir: PathBuf,
    profile: Arc<Profile>,
    rx: Current,
    slots: Arc<Semaphore>,
}

#[derive(Clone)]
pub struct VerifiedRead {
    gate: Gate,
    approved: Arc<Checkpoint>,
}

impl VerifiedRead {
    /// Synchronous target-side check just before a read, including buffered
    /// requests on an established HTTPS stream. Returns only the roster version.
    pub fn confirm(&self, source: &str, target: &str) -> Result<u64> {
        let profile = &self.gate.profile;
        if profile.route.source != source || profile.route.target != target {
            return Err(bad("wrong device route"));
        }
        let current = valid(&self.gate.rx, Some(&self.approved))?;
        let latest = profile.checkpoint(&self.gate.dir)?;
        if latest.binding != current.binding || latest.version < current.version {
            return Err(bad("device route changed"));
        }
        valid(&self.gate.rx, Some(&self.approved))?;
        Ok(latest.version)
    }
}

trait Wire: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Wire for T {}
type Stream = Box<dyn Wire>;

async fn is_device(stream: &mut TcpStream) -> Result<bool> {
    let mut tag = [0; 4];
    if stream.peek(&mut tag[..1]).await? == 1 && tag[0] == 0x16 {
        return Ok(false);
    }
    stream.read_exact(&mut tag).await?;
    if tag != DEVICE_PREFIX {
        return Err(bad("unknown protocol"));
    }
    Ok(true)
}

impl Accept<TcpStream, Router> for Gate {
    type Stream = Stream;
    type Service = Router;
    type Future = Pin<Box<dyn Future<Output = Result<(Stream, Router)>> + Send>>;

    fn accept(&self, mut stream: TcpStream, management: Router) -> Self::Future {
        let gate = self.clone();
        Box::pin(async move {
            stream.set_nodelay(true)?;
            if gate.shared
                && !timeout(SETUP, is_device(&mut stream))
                    .await
                    .map_err(|_| bad("protocol timeout"))??
            {
                return Ok((Box::new(stream) as Stream, management));
            }
            let permit = gate
                .slots
                .clone()
                .try_acquire_owned()
                .map_err(|_| bad("device busy"))?;
            let approved = valid(&gate.rx, None)?;
            let setup = authenticate(stream, &gate.profile, gate.dir.clone(), &approved);
            let mut protected = timeout(SETUP, guarded(gate.rx.clone(), &approved, setup))
                .await
                .map_err(|_| bad("device TLS timed out"))??;
            valid(&gate.rx, Some(&approved))?;
            let (mut pipe, inner) = duplex(16 * 1024);
            let proof = VerifiedRead {
                gate: gate.clone(),
                approved: approved.clone(),
            };
            let app = gate.reads.clone().layer(Extension(proof));
            tokio::spawn(async move {
                let _permit = permit;
                let _ = guarded(gate.rx, &approved, async {
                    copy_bidirectional(&mut pipe, &mut protected).await?;
                    Ok(())
                })
                .await;
            });
            Ok((Box::new(inner) as Stream, app))
        })
    }
}

fn permitted(addr: SocketAddr) -> bool {
    matches!(addr,SocketAddr::V4(a) if (a.ip().is_loopback() || a.ip().is_private()) && a.port()>=1024)
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceClient {
    pub target: String,
    listen: u16,
    remote: SocketAddrV4,
    directory: PathBuf,
    network: String,
    authority: String,
}

impl DeviceClient {
    pub fn validate(&self, node: &str, management: SocketAddr) -> Result<()> {
        if !id(node)
            || !id(&self.target)
            || self.target == node
            || node == "A"
            || self.target == "A"
            || !id(&self.network)
            || self.listen < 1024
            || self.listen == management.port()
            || self.listen == self.remote.port()
            || !permitted(self.remote.into())
            || !self.directory.is_absolute()
            || self.directory.to_str().is_none()
        {
            return Err(bad("invalid device client"));
        }
        key(&self.authority)?;
        Ok(())
    }
    pub fn store(&self) -> DeviceStore {
        DeviceStore {
            directory: self.directory.clone(),
            network: self.network.clone(),
            authority: self.authority.clone(),
        }
    }
    pub async fn serve(self, source: String) {
        let profile = Profile {
            client: true,
            route: Route {
                source,
                target: self.target,
                service: "node-read-v1".into(),
            },
            listen: self.listen,
            upstream: self.remote.port(),
            shared_target: Some(self.remote),
            pin: Some((self.network, self.authority)),
        };
        loop {
            let _ = super::serve(&self.directory, profile.clone()).await;
            eprintln!("device client unavailable");
            sleep(Duration::from_secs(5)).await;
        }
    }
}

#[derive(Clone)]
pub struct DeviceStore {
    directory: PathBuf,
    network: String,
    authority: String,
}

impl DeviceStore {
    pub fn receive(&self, node: &str, data: &[u8]) -> Result<(u64, i64)> {
        let signed: crate::policy::Signed =
            serde_json::from_slice(data).map_err(|_| bad("invalid roster"))?;
        let roster = &signed.body.roster;
        let reply = (roster.version, roster.expires_unix);
        let mut store = Store::open(&self.directory)?;
        if store.identity.local.as_deref() != Some(node)
            || store.identity.root != self.authority
            || store.identity.network != self.network
        {
            return Err(bad("wrong recipient"));
        }
        store.apply(signed, now())?;
        Ok(reply)
    }
}
