//! One provisioned service per route. No address or action arrives
//! from the wire. The end-to-end application TLS and grants are unchanged.
use super::{
    now,
    policy::{Binding, Route},
    state_io::*,
    store::Store,
    tls,
};
use serde::Deserialize;
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, TcpStream},
    sync::{Semaphore, watch},
    time::{Instant, sleep, timeout},
};
use tokio_rustls::TlsStream;

#[path = "bridge/ingress.rs"]
pub(crate) mod ingress;

// On the shared TCP port, a prefix only selects the outer device handshake.
// The authenticated route and both TLS layers are still mandatory.
const DEVICE_PREFIX: &[u8] = b"CPD1";
const MAX_ACTIVE: usize = 16;
const CHECK: Duration = Duration::from_millis(250);
const CUTOFF: Duration = Duration::from_secs(2);
const SETUP: Duration = Duration::from_secs(10);

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    client: bool,
    route: Route,
    listen: u16,
    upstream: u16,
    #[serde(skip)]
    pin: Option<(String, String)>,
    #[serde(skip)]
    shared_target: Option<SocketAddrV4>,
}

fn local(port: u16) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)
}

struct Checkpoint {
    binding: Binding,
    version: u64,
    checked: Instant,
}

impl Profile {
    fn store<'a>(&self, dir: &'a Path) -> Result<Store<'a>> {
        let store = Store::open(dir)?;
        if let Some((network, root)) = &self.pin
            && (store.identity.network != *network || store.identity.root != *root)
        {
            return Err(bad("wrong device authority"));
        }
        Ok(store)
    }

    fn check(&self) -> Result<()> {
        if self.listen < 1024
            || self.upstream < 1024
            || self.upstream == self.listen
            || self.route.service != "node-read-v1"
            || !id(&self.route.source)
            || !id(&self.route.target)
            || self.route.source == self.route.target
        {
            return Err(bad("invalid node read profile"));
        }
        Ok(())
    }
    fn checkpoint(&self, dir: &Path) -> Result<Checkpoint> {
        let mut state = self.store(dir)?;
        let binding = state.binding(&self.route, self.client, now())?;
        let version = state
            .current
            .as_ref()
            .ok_or_else(|| bad("no device roster"))?
            .body
            .roster
            .version;
        Ok(Checkpoint {
            binding,
            version,
            checked: Instant::now(),
        })
    }
}

type Current = watch::Receiver<Option<Arc<Checkpoint>>>;

fn valid(state: &Current, since: Option<&Checkpoint>) -> Result<Arc<Checkpoint>> {
    let new = state
        .borrow()
        .clone()
        .ok_or_else(|| bad("device link disabled"))?;
    if new.checked.elapsed() >= CUTOFF
        || since.is_some_and(|s| s.binding != new.binding || s.version > new.version)
    {
        return Err(bad("device approval changed or stalled"));
    }
    Ok(new)
}

// Re-read the pinned state even when A is offline. A corrupt file, stale
// reader, expired roster or clock rollback closes the affected route.
async fn observe(dir: PathBuf, profile: Arc<Profile>, tx: watch::Sender<Option<Arc<Checkpoint>>>) {
    let mut previous = 0;
    loop {
        let config = profile.clone();
        let base = dir.clone();
        let next = tokio::task::spawn_blocking(move || config.checkpoint(&base)).await;
        let fresh = match next {
            Ok(Ok(v)) if v.version >= previous => {
                previous = v.version;
                Some(Arc::new(v))
            }
            _ => None,
        };
        if tx.send(fresh).is_err() {
            return;
        }
        sleep(CHECK).await;
    }
}

async fn recheck(profile: &Profile, dir: PathBuf, approved: &Checkpoint) -> Result<()> {
    let conf = profile.clone();
    let after = tokio::task::spawn_blocking(move || conf.checkpoint(&dir))
        .await
        .map_err(|_| bad("cannot recheck device route"))??;
    if after.version < approved.version || after.binding != approved.binding {
        return Err(bad("route changed during handshake"));
    }
    Ok(())
}

async fn authenticate(
    stream: TcpStream,
    profile: &Profile,
    dir: PathBuf,
    approved: &Checkpoint,
) -> Result<TlsStream<TcpStream>> {
    let conf = profile.clone();
    let base = dir.clone();
    let (fresh, secret) = tokio::task::spawn_blocking(move || {
        let mut store = conf.store(&base)?;
        let binding = store.binding(&conf.route, conf.client, now())?;
        Ok::<_, std::io::Error>((binding, store.secret()?))
    })
    .await
    .map_err(|_| bad("cannot load device identity"))??;
    if fresh != approved.binding {
        return Err(bad("stale authorization"));
    }
    stream.set_nodelay(true)?;
    let session = tls::handshake(stream, profile.client, &fresh, secret).await?;
    recheck(profile, dir, approved).await?;
    Ok(session)
}

async fn connect(
    stream: TcpStream,
    profile: &Profile,
    dir: PathBuf,
    approved: &Checkpoint,
) -> Result<(TcpStream, TlsStream<TcpStream>)> {
    if profile.client {
        stream.set_nodelay(true)?;
        let mut server = TcpStream::connect(
            profile
                .shared_target
                .unwrap_or_else(|| local(profile.upstream)),
        )
        .await?;
        if profile.shared_target.is_some() {
            server.write_all(DEVICE_PREFIX).await?;
        }
        let session = authenticate(server, profile, dir, approved).await?;
        Ok((stream, session))
    } else {
        let session = authenticate(stream, profile, dir, approved).await?;
        let app = TcpStream::connect(local(profile.upstream)).await?;
        app.set_nodelay(true)?;
        Ok((app, session))
    }
}

async fn guarded<T>(
    mut rx: Current,
    approved: &Checkpoint,
    work: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    tokio::pin!(work);
    loop {
        let deadline = valid(&rx, Some(approved))?.checked + CUTOFF;
        tokio::select! {
            biased;
            _=tokio::time::sleep_until(deadline)=>return Err(bad("device verification stalled")),
            e=rx.changed()=>{e.map_err(|_|bad("device verification stopped"))?;},
            result=&mut work=>return result,
        }
    }
}

async fn session(
    stream: TcpStream,
    profile: Arc<Profile>,
    dir: PathBuf,
    rx: Current,
) -> Result<()> {
    let approved = valid(&rx, None)?;
    guarded(rx.clone(), &approved, async {
        let (mut plain, mut tls) = timeout(SETUP, connect(stream, &profile, dir, &approved))
            .await
            .map_err(|_| bad("device TLS timed out"))??;
        valid(&rx, Some(&approved))?;
        tokio::io::copy_bidirectional(&mut plain, &mut tls).await?;
        Ok(())
    })
    .await
}

pub async fn serve(dir: &Path, profile: Profile) -> Result<()> {
    profile.check()?;
    let profile = Arc::new(profile);
    let listener = TcpListener::bind(local(profile.listen)).await?;
    let (tx, mut rx) = watch::channel(None);
    tokio::spawn(observe(dir.to_owned(), profile.clone(), tx));
    rx.changed().await.map_err(|_| bad("no local approval"))?;
    let slots = Arc::new(Semaphore::new(MAX_ACTIVE));
    loop {
        let (stream, _) = listener.accept().await?;
        let Ok(permit) = slots.clone().try_acquire_owned() else {
            continue;
        };
        if valid(&rx, None).is_err() {
            // Fixed, local event without keys, names, client inputs or addresses.
            // A denial is observed here before any application connection opens.
            eprintln!("device route unavailable");
            continue;
        }
        let (conf, base, state) = (profile.clone(), dir.to_owned(), rx.clone());
        tokio::spawn(async move {
            let _slot = permit;
            let _ = session(stream, conf, base, state).await;
        });
    }
}
