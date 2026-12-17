use super::{
    http::{Gateway, error, message},
    owner::Sessions,
    read,
};
use axum::{body::Body, http::Request, response::Response};
use futures_util::StreamExt;
use hyper::{server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use rustls_acme::{AcmeConfig, caches::DirCache, is_tls_alpn_challenge};
use std::{
    convert::Infallible,
    env, fs,
    io::{self, Write},
    net::{Ipv4Addr, SocketAddr},
    os::unix::fs::MetadataExt,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, UnixListener},
    sync::Semaphore,
    time::timeout,
};
use tokio_rustls::{LazyConfigAcceptor, rustls::ServerConfig};

const HOST: &str = "cluster.aglearn.ai";
const ORIGIN: &str = "https://cluster.aglearn.ai";
const CONTROL: &str = "/run/clusterpilot-web/owner.sock";
const STATE: &str = "/var/lib/clusterpilot-web";
const UI: &str = "http://127.0.0.1:7412";
const USAGE: &str = "usage: clusterpilot-web serve|issue|handoff|revoke-all";
fn redirect(req: Request<Body>) -> Response {
    let authority = req.headers().get("host").and_then(|v| v.to_str().ok());
    if !matches!(authority, Some(HOST) | Some("cluster.aglearn.ai:80")) {
        return error(404, "");
    }
    if !matches!(req.method().as_str(), "GET" | "HEAD") {
        return error(400, "HTTPS required");
    }
    let mut r = message(301, "", "text/plain");
    r.headers_mut()
        .insert("location", format!("{ORIGIN}/").parse().unwrap());
    r.headers_mut()
        .insert("cache-control", "no-store".parse().unwrap());
    r
}
#[derive(Clone, Copy)]
pub(super) enum Entry {
    Control,
    Plain,
    Secure(SocketAddr),
}
pub(super) async fn serve_io<I: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    io: I,
    entry: Entry,
    gate: Arc<Gateway>,
) {
    let service = service_fn(move |req: Request<hyper::body::Incoming>| {
        let gate = gate.clone();
        async move {
            let req = req.map(Body::new);
            Ok::<_, Infallible>(match entry {
                Entry::Plain => redirect(req),
                Entry::Control => gate.control(req),
                Entry::Secure(peer) => gate.handle(req, peer).await,
            })
        }
    });
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(8))
        .max_buf_size(16384)
        .keep_alive(false);
    let _ = timeout(
        Duration::from_secs(90),
        builder.serve_connection(TokioIo::new(io), service),
    )
    .await;
}
async fn serve_local(sock: UnixListener, gate: Arc<Gateway>) -> io::Result<()> {
    let slots = Arc::new(Semaphore::new(8));
    loop {
        let permit = slots.clone().acquire_owned().await.unwrap();
        let (io, _) = sock.accept().await?;
        let gate = gate.clone();
        tokio::spawn(async move {
            let _slot = permit;
            serve_io(io, Entry::Control, gate).await;
        });
    }
}
type Tls = (Arc<ServerConfig>, Arc<ServerConfig>);
async fn serve_tcp(sock: TcpListener, gate: Arc<Gateway>, tls: Option<Tls>) -> io::Result<()> {
    let slots = Arc::new(Semaphore::new(if tls.is_some() { 160 } else { 48 }));
    loop {
        let permit = slots.clone().acquire_owned().await.unwrap();
        let (io, peer) = sock.accept().await?;
        let gate = gate.clone();
        let tls = tls.clone();
        tokio::spawn(async move {
            let _slot = permit;
            let Some((cert, challenge)) = tls else {
                return serve_io(io, Entry::Plain, gate).await;
            };
            let handshake = async move {
                let start = LazyConfigAcceptor::new(Default::default(), io).await.ok()?;
                if start.client_hello().server_name() != Some(HOST) {
                    return None;
                }
                if is_tls_alpn_challenge(&start.client_hello()) {
                    start
                        .into_stream(challenge)
                        .await
                        .ok()?
                        .shutdown()
                        .await
                        .ok()?;
                    return None;
                }
                start.into_stream(cert).await.ok()
            };
            if let Ok(Some(stream)) = timeout(Duration::from_secs(8), handshake).await {
                serve_io(stream, Entry::Secure(peer), gate).await;
            }
        });
    }
}
async fn admin(command: &str) -> io::Result<()> {
    if !matches!(command, "issue" | "handoff" | "revoke-all") {
        return Err(io::Error::other(USAGE));
    }
    let bad = || io::Error::other("local control unavailable");
    let client = reqwest::Client::builder()
        .no_proxy()
        .unix_socket(CONTROL)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4))
        .build()
        .map_err(|_| bad())?;
    let mut res = client
        .post(format!("http://localhost/{command}"))
        .send()
        .await
        .map_err(|_| bad())?;
    if res.status() != 200 {
        return Err(bad());
    }
    let mut body = Vec::new();
    while let Some(bytes) = res.chunk().await.map_err(|_| bad())? {
        if body.len() + bytes.len() > 64 {
            return Err(bad());
        }
        body.extend_from_slice(&bytes);
    }
    io::stdout().write_all(&body)
}
struct Cleanup;
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(CONTROL);
    }
}
pub async fn run() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [arg] = args.as_slice() else {
        return Err(io::Error::other(USAGE));
    };
    if arg != "serve" {
        return admin(arg).await;
    }
    let ip = env::var("CP_WEB_BIND")
        .ok()
        .and_then(|s| s.parse::<Ipv4Addr>().ok())
        .filter(|ip| !ip.is_unspecified())
        .ok_or_else(|| io::Error::other("CP_WEB_BIND needs a dedicated IPv4 address"))?;
    let dir = env::var_os("CREDENTIALS_DIRECTORY")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("no credentials directory"))?;
    let token = service_credential(&dir)?;
    let secret = std::str::from_utf8(&token).unwrap_or("").trim();
    if secret.len() < 32 || !secret.is_ascii() || secret.contains(['\r', '\n']) {
        return Err(io::Error::other("owner credential unavailable"));
    }
    let sessions = Sessions::open(Path::new(STATE).join("owner.json"), HOST, ORIGIN)
        .map_err(|_| io::Error::other("invalid owner state"))?;
    let gate = Gateway::new(
        sessions,
        ORIGIN.into(),
        "public".into(),
        UI.into(),
        secret.into(),
    )?;
    *gate
        .network
        .lock()
        .map_err(|_| io::Error::other("invalid network state"))? = super::network::Controls::load(
        Path::new("/etc/clusterpilot"),
        Path::new(STATE),
        Path::new("/run"),
    );
    let ctrl = UnixListener::bind(CONTROL)?;
    let _cleanup = Cleanup;
    fs::set_permissions(CONTROL, fs::Permissions::from_mode(0o600))?;
    let listener = TcpListener::bind((ip, 443)).await?;
    let plain = TcpListener::bind((ip, 80)).await.ok();
    let mut state = AcmeConfig::new([HOST])
        .cache(DirCache::new(Path::new(STATE).join("acme-rust")))
        .directory_lets_encrypt(true)
        .state();
    let tls = (
        state.default_rustls_config(),
        state.challenge_rustls_config(),
    );
    let renew = async move {
        while let Some(event) = state.next().await {
            if event.is_err() {
                eprintln!("certificate renewal unavailable")
            }
        }
        Err(io::Error::other("certificate renewal stopped"))
    };
    let plain_gate = gate.clone();
    let redirect = async move {
        if let Some(sock) = plain {
            serve_tcp(sock, plain_gate, None).await
        } else {
            eprintln!("HTTP listener unavailable, serving HTTPS only");
            std::future::pending().await
        }
    };
    tokio::select! {
    r=serve_tcp(listener,gate.clone(),Some(tls))=>r,
    r=serve_local(ctrl,gate)=>r,
    r=redirect=>r,
    r=renew=>r,
    r=tokio::signal::ctrl_c()=>r,
    }
}

fn service_credential(dir: &Path) -> io::Result<Vec<u8>> {
    let path = dir.join("owner");
    // systemd exposes LoadCredential to DynamicUser with a read-only user
    // ACL. The ACL mask appears as group read, even when the group has no
    // access. Only accept that layout under our own protected service path.
    if dir == Path::new("/run/credentials/clusterpilot-web.service") {
        let parent = dir.symlink_metadata()?;
        let file = path.symlink_metadata()?;
        if parent.is_dir()
            && parent.uid() == 0
            && parent.gid() == 0
            && parent.mode() & 0o7777 == 0o550
            && file.is_file()
            && file.nlink() == 1
            && file.uid() == 0
            && file.gid() == 0
            && file.mode() & 0o7777 == 0o440
            && dir.canonicalize()? == dir
        {
            return read(&path, 4096, 0o7337);
        }
    }
    read(&path, 4096, 0o077)
}
