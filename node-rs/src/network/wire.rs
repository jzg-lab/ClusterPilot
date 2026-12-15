//! Only enrolled devices can exchange public decisions and acknowledgements.
//! Network control has a distinct ALPN, never a service connection or grant.
use super::*;
use crate::{policy::Binding, tls};
use std::{net::SocketAddrV4, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::JoinSet,
    time::{sleep, timeout},
};

const LIMIT: usize = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
    Prepare(Prepare),
    Accept(Box<Accept>),
    Push(Box<Decision>),
    Sync(Receipt),
    Status,
    Observe(observe::Challenge),
    Publication(observe::Challenge),
    Sample(sample::Query),
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Reply {
    Promised(Promise, Option<Box<Approval>>),
    Voted(Vote),
    Stored(Receipt),
    Update(Box<Decision>),
    Removed,
    Observed(observe::Proof),
    Publication(observe::Publication),
    Ahead(Head),
    Busy(Ballot),
    Sample(sample::Receipt),
    Denied,
}

#[derive(Clone)]
pub(super) struct Context {
    pub dir: PathBuf,
    pub plan: Plan,
    pub local: Local,
    root: String,
    // Optional local EasyTier forwards. Only loopback, never a remote-
    // provided dial target. The same mutual TLS checks apply in both modes.
    forwards: Option<u16>,
}
fn forwards(dir: &Path) -> Result<Option<u16>> {
    let file = dir.join("forward-base.json");
    match decode::<u16>(&file) {
        Ok(base @ 1024..=65280) => Ok(Some(base)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(bad("invalid local forwarding range")),
    }
}

fn loopback(port: u16) -> SocketAddrV4 {
    SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, port)
}

fn listen(s: &Store) -> Result<SocketAddrV4> {
    let assigned = s.participant()?.device(&s.local.id)?.sync;
    Ok(if forwards(&s.path)?.is_some() {
        loopback(assigned.port())
    } else {
        assigned
    })
}
impl Context {
    pub fn new(s: &Store) -> Result<Self> {
        Ok(Self {
            dir: s.path.clone(),
            plan: s.participant()?.clone(),
            local: s.local.clone(),
            root: s.trust.root.clone(),
            forwards: forwards(&s.path)?,
        })
    }
    fn binding(&self, source: &str, target: &str) -> Result<Binding> {
        let source = key(&self.plan.device(source)?.public)?;
        let target = key(&self.plan.device(target)?.public)?;
        let mut alpn = b"clusterpilot-network/1/".to_vec();
        alpn.extend_from_slice(
            digest("channel", &(&self.root, &self.plan.network, source, target))?.as_bytes(),
        );
        Ok(Binding {
            alpn,
            source,
            target,
        })
    }
    async fn send(&self, to: &str, request: Request) -> Result<Reply> {
        if to == self.local.id {
            return handle(self, &self.local.id, request);
        }
        let remote = self.plan.device(to)?;
        let endpoint = if let Some(base) = self.forwards {
            if remote.ipv4.octets()[..3] != self.plan.device(&self.local.id)?.ipv4.octets()[..3] {
                return Err(bad("local forwarding requires the same /24"));
            }
            loopback(base + u16::from(remote.ipv4.octets()[3]))
        } else {
            remote.sync
        };
        self.send_to(to, endpoint, request).await
    }
    async fn send_to(&self, to: &str, endpoint: SocketAddrV4, request: Request) -> Result<Reply> {
        let b = self.binding(&self.local.id, to)?;
        let mut s = TcpStream::connect(endpoint).await?;
        // This selector only chooses a verifier. Both TLS signatures remain mandatory.
        s.write_all(&selector(&b.source)).await?;
        let mut channel = tls::handshake(s, true, &b, self.local.secret.clone()).await?;
        write_frame(&mut channel, &request).await?;
        read_frame(&mut channel).await
    }

    // A local, pre-provisioned no-TUN forward may carry sync. The command
    // does not change addresses, open a port or accept a key from the tunnel.
    pub async fn sync_via(&self, to: &str, port: u16, r: Receipt) -> Result<Reply> {
        if port == 0 || to == self.local.id {
            return Err(bad("invalid local forward"));
        }
        let local = SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, port);
        timeout(TIMEOUT, self.send_to(to, local, Request::Sync(r)))
            .await
            .map_err(|_| bad("forwarded synchronization timed out"))?
    }

    pub async fn exchange(
        &self,
        recipients: Vec<String>,
        request: Request,
    ) -> Vec<(String, Reply)> {
        let mut pending = JoinSet::new();
        let mut replies = Vec::new();
        let permits = Arc::new(Semaphore::new(16));
        let context = Arc::new(self.clone());
        for to in recipients {
            let ctx = context.clone();
            let req = request.clone();
            let permit = permits.clone();
            pending.spawn(async move {
                let _guard = permit.acquire_owned().await.ok()?;
                let reply = timeout(TIMEOUT, ctx.send(&to, req)).await.ok()?.ok()?;
                Some((to, reply))
            });
        }
        while let Some(result) = pending.join_next().await {
            if let Ok(Some(r)) = result {
                replies.push(r);
            }
        }
        replies
    }
}

fn selector(public: &[u8; 32]) -> [u8; 32] {
    let mut out = [0; 32];
    out.copy_from_slice(ring::digest::digest(&ring::digest::SHA256, public).as_ref());
    out
}

async fn read_frame<T: serde::de::DeserializeOwned>(s: &mut (impl AsyncRead + Unpin)) -> Result<T> {
    let n = s.read_u32().await? as usize;
    if n == 0 || n > LIMIT {
        return Err(bad("invalid network frame size"));
    }
    let mut bytes = vec![0; n];
    s.read_exact(&mut bytes).await?;
    serde_json::from_slice(&bytes).map_err(|_| bad("invalid network message"))
}
async fn write_frame(s: &mut (impl AsyncWrite + Unpin), data: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(data)?;
    if bytes.len() > LIMIT {
        return Err(bad("network message too large"));
    }
    s.write_u32(bytes.len() as u32).await?;
    s.write_all(&bytes).await?;
    s.flush().await
}

fn handle(ctx: &Context, from: &str, req: Request) -> Result<Reply> {
    let mut s = Store::open(&ctx.dir)?;
    // Check again *after* mutual TLS, including when the connection was
    // opened before retirement or the port now belongs to another device.
    let old = s.participant()?.clone();
    if old.device(from)?.public != ctx.plan.device(from)?.public
        || s.local.public != ctx.local.public
    {
        return Err(bad("peer no longer enrolled"));
    }
    match req {
        Request::Sample(q) => sample::answer(&s, from, q),
        Request::Publication(challenge) => {
            if old != ctx.plan || !old.manager(from) || !old.publisher(&s.local.id) {
                return Err(bad("expected current manager and designated publisher"));
            }
            drop(s);
            Ok(Reply::Publication(observe::publication(
                ctx, from, &challenge,
            )?))
        }
        Request::Observe(challenge) => {
            drop(s);
            Ok(Reply::Observed(observe::sample(ctx, from, &challenge)?))
        }
        Request::Status => Ok(Reply::Stored(s.receipt()?)),
        Request::Prepare(prepare) => {
            if !old.manager(from)
                || !old.manager(&s.local.id)
                || prepare.parent != s.state.head.digest
            {
                return Err(bad("prepare requires current managers"));
            }
            if prepare.ballot < s.state.slot.promised {
                return Ok(Reply::Busy(s.state.slot.promised));
            }
            let p = s.state.slot.promise(from, &prepare, &old, &s.local)?;
            s.flush()?;
            Ok(Reply::Promised(
                p,
                s.state.slot.accepted.map(|(_, a)| Box::new(a)),
            ))
        }
        Request::Accept(a) => {
            a.approval.check(&old, &s.trust, &s.history)?;
            if a.approval.plan.issued_unix > crate::now() {
                return Err(bad("approval from the future"));
            }
            let v = s.state.slot.accept(from, &a, &old, &s.local)?;
            s.flush()?;
            Ok(Reply::Voted(v))
        }
        Request::Push(item) => {
            s.commit(*item)?;
            if s.local.registered(s.plan()?) {
                Ok(Reply::Stored(s.receipt()?))
            } else {
                Ok(Reply::Removed)
            }
        }
        Request::Sync(receipt) => {
            let stored = &receipt.stored;
            if receipt.who != from || stored.version == 0 {
                return Err(bad("wrong sync identity"));
            }
            if stored.version > old.version {
                return Ok(Reply::Ahead(s.state.head));
            }
            if stored.version < old.version {
                let n = stored.version as usize;
                receipt.verify(s.chain[n - 1].plan())?;
                return Ok(Reply::Update(Box::new(s.chain[n].clone())));
            }
            s.note(receipt)?;
            Ok(Reply::Stored(s.receipt()?))
        }
    }
}

async fn incoming(dir: &Path, mut socket: TcpStream) -> Result<()> {
    let mut hint = [0; 32];
    socket.read_exact(&mut hint).await?;
    let ctx = Context::new(&Store::open(dir)?)?;
    let peer = ctx
        .plan
        .devices
        .iter()
        .find(|d| key(&d.public).is_ok_and(|k| selector(&k) == hint))
        .ok_or_else(|| bad("unknown peer"))?;
    if peer.id == ctx.local.id {
        return Err(bad("unexpected self connection"));
    }
    let b = ctx.binding(&peer.id, &ctx.local.id)?;
    let mut s = tls::handshake(socket, false, &b, ctx.local.secret.clone()).await?;
    let request = read_frame(&mut s).await?;
    let from = peer.id.clone();
    let reply = tokio::task::spawn_blocking(move || handle(&ctx, &from, request))
        .await
        .map_err(|_| bad("network handler stopped"))??;
    write_frame(&mut s, &reply).await?;
    s.shutdown().await
}

pub(super) async fn serve(dir: &Path, addr: SocketAddrV4) -> Result<Value> {
    let allowed = || -> Result<()> {
        let s = Store::open(dir)?;
        if listen(&s)? != addr {
            return Err(bad("listen address differs from signed plan"));
        }
        Ok(())
    };
    allowed()?;
    let listener = TcpListener::bind(addr).await?;
    let path = dir.to_owned();
    let mut sync = tokio::spawn(async move {
        loop {
            sleep(Duration::from_secs(3)).await;
            let _ = super::sync(&path).await;
        }
    });
    let limit = Arc::new(Semaphore::new(32));
    let mut check = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = check.tick() => {
                if let Err(e) = allowed() {
                    sync.abort();
                    return Err(e);
                }
            }
            _ = &mut sync => return Err(bad("background synchronization stopped")),
            result = listener.accept() => {
                let (socket,_) = result?;
                if let Ok(permit) = limit.clone().try_acquire_owned() {
                    let path = dir.to_owned();
                    tokio::spawn(async move {
                        let _guard = permit;
                        let _ = timeout(TIMEOUT,incoming(&path,socket)).await;
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::tests::Fixture;

    #[tokio::test]
    async fn removal_between_mutual_tls_and_request_is_enforced_on_the_receiver() {
        let mut lab = Fixture::new();
        let mut next = lab.next();
        let departing = next.devices.pop().unwrap();
        let decision = lab.signed(next.clone(), &[0, 1]);
        let target = lab.peers.remove(0);
        let dir = target.path.clone();
        let server = Context::new(&target).unwrap();
        drop(target);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut pending = Vec::new();
        for peer in [&lab.peers[4], &lab.peers[3]] {
            let ctx = Context::new(peer).unwrap();
            let id = &ctx.local.id;
            let b = ctx.binding(id, &server.local.id).unwrap();
            let mut socket = TcpStream::connect(address).await.unwrap();
            let (stream, _) = listener.accept().await.unwrap();
            let path = dir.clone();
            let worker = tokio::spawn(async move { incoming(&path, stream).await });
            socket.write_all(&selector(&b.source)).await.unwrap();
            let channel = tls::handshake(socket, true, &b, ctx.local.secret)
                .await
                .unwrap();
            pending.push((id.clone(), channel, worker));
        }
        // Both sessions were opened against v1. Only the receiver learns
        // about the removal before the clients transmit their first frame.
        Store::open(&dir).unwrap().commit(decision).unwrap();
        for (id, mut channel, worker) in pending {
            write_frame(&mut channel, &Request::Status).await.unwrap();
            let reply = timeout(TIMEOUT, read_frame::<Reply>(&mut channel))
                .await
                .unwrap();
            let handled = worker.await.unwrap();
            if id == departing.id {
                assert!(reply.is_err());
                assert_eq!(handled.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
            } else {
                let Reply::Stored(receipt) = reply.unwrap() else {
                    panic!("missing receipt")
                };
                receipt.verify(&next).unwrap();
                handled.unwrap();
            }
        }
    }
}
