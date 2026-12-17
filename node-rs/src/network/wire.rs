//! Only enrolled devices can exchange public decisions and acknowledgements.
//! Network control has a distinct ALPN, never a service connection or grant.
use super::*;
use crate::{policy::Binding, tls};
use std::{collections::BTreeMap, net::SocketAddrV4, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::JoinSet,
    time::{sleep, timeout},
};

const LIMIT: usize = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(4);
const SAMPLE_SETUP_DELAY: Duration = Duration::from_millis(300);
const RETIREMENT_SETUP: Duration = Duration::from_millis(1500);
type Channel = tokio_rustls::TlsStream<TcpStream>;

fn request_timeout(request: &Request) -> Duration {
    match request {
        Request::Publication(_) => observe::PUBLICATION_WINDOW,
        Request::Observe(_) => observe::OBSERVATION_REQUEST_TIMEOUT,
        _ => TIMEOUT,
    }
}

// Keys include peers which did not answer. A failed setup must never cause
// a fresh connection to be opened to a retired identity after local commit.
#[derive(Default)]
pub(super) struct Retirements(BTreeMap<String, (u64, Option<Channel>)>);

impl Retirements {
    pub fn drain(&self, dir: &Path) -> Option<File> {
        if self.0.values().any(|(_, channel)| channel.is_some()) {
            return retirement::hold_forward(dir);
        }
        None
    }

    pub fn contains(&self, who: &str) -> bool {
        self.0.contains_key(who)
    }

    // A direct reply on this one-use authenticated channel only confirms
    // delivery. It is neither a current member receipt nor proof of eviction.
    pub async fn deliver(
        self,
        local: &str,
        request: &Request,
    ) -> (BTreeMap<String, Value>, Vec<(String, u64, Receipt)>) {
        let mut pending = JoinSet::new();
        let mut results = BTreeMap::new();
        let mut proofs = Vec::new();
        for (who, (incarnation, channel)) in self.0 {
            let state = if who == local { "local" } else { "unconfirmed" };
            results.insert(
                who.clone(),
                json!({"device":who,"incarnation":incarnation,"state":state}),
            );
            if let Some(mut channel) = channel {
                let request = request.clone();
                pending.spawn(async move {
                    let reply = timeout(TIMEOUT, transact(&mut channel, &request)).await;
                    Some((who, incarnation, reply.ok()?.ok()?))
                });
            }
        }
        while let Some(r) = pending.join_next().await {
            if let Ok(Some((who, incarnation, reply))) = r {
                match reply {
                    Reply::Retired(proof) => proofs.push((who, incarnation, proof)),
                    // Legacy peers acknowledge only on the mTLS session.
                    Reply::Removed => {
                        if let Some(result) = results.get_mut(&who) {
                            result["state"] = json!("acknowledged");
                        }
                    }
                    _ => {}
                }
            }
        }
        (results, proofs)
    }
}

async fn transact(channel: &mut Channel, request: &Request) -> Result<Reply> {
    write_frame(channel, request).await?;
    read_frame(channel).await
}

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
    Retired(Receipt),
    Observed(observe::Proof),
    Publication(observe::Publication),
    Ahead(Head),
    Busy(Ballot),
    Sample(sample::Receipt),
    // The target did not execute this sample. Sent only on the current
    // authenticated channel before signing or recording any receipt.
    SampleNotExecuted { request_id: String, head: Head },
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
pub(super) fn forwards(dir: &Path) -> Result<Option<u16>> {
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
    fn endpoint(&self, to: &str) -> Result<SocketAddrV4> {
        let remote = self.plan.device(to)?;
        Ok(if let Some(base) = self.forwards {
            if remote.ipv4.octets()[..3] != self.plan.device(&self.local.id)?.ipv4.octets()[..3] {
                return Err(bad("local forwarding requires the same /24"));
            }
            loopback(base + u16::from(remote.ipv4.octets()[3]))
        } else {
            remote.sync
        })
    }
    async fn connect(&self, to: &str, endpoint: SocketAddrV4) -> Result<Channel> {
        let b = self.binding(&self.local.id, to)?;
        let mut s = TcpStream::connect(endpoint).await?;
        s.set_nodelay(true)?;
        // This selector only chooses a verifier. Both TLS signatures remain mandatory.
        s.write_all(&selector(&b.source)).await?;
        tls::handshake(s, true, &b, self.local.secret.clone()).await
    }
    pub(super) async fn send(&self, to: &str, request: Request) -> Result<Reply> {
        if to == self.local.id {
            return handle(self, &self.local.id, request);
        }
        self.send_to(to, self.endpoint(to)?, request).await
    }
    async fn send_to(&self, to: &str, endpoint: SocketAddrV4, request: Request) -> Result<Reply> {
        let mut channel = self.connect(to, endpoint).await?;
        transact(&mut channel, &request).await
    }

    // An overlay reconnect may stall the first TLS setup. After 300 ms
    // allow one concurrent setup to the exact same authenticated endpoint.
    // Drop the loser before sending any application frame. Never race a
    // request, a denial or an uncertain reply. Both setups share TIMEOUT.
    async fn sample_channel(&self, to: &str) -> Result<(Channel, bool)> {
        let endpoint = self.endpoint(to)?;
        let first = self.connect(to, endpoint);
        tokio::pin!(first);
        tokio::select! {
            result = &mut first => Ok((result?, false)),
            _ = sleep(SAMPLE_SETUP_DELAY) => {
                let second = self.connect(to, endpoint);
                tokio::pin!(second);
                // A failed extra handshake must not cancel a working one.
                // Never change the endpoint, identity or overall deadline.
                let channel = tokio::select! {
                    result = &mut first => match result {
                        Ok(channel) => channel,
                        Err(_) => second.await?,
                    },
                    result = &mut second => match result {
                        Ok(channel) => channel,
                        Err(_) => first.await?,
                    },
                };
                Ok((channel, true))
            }
        }
    }

    pub async fn send_sample(&self, to: &str, query: sample::Query) -> Result<(Reply, bool)> {
        timeout(TIMEOUT, async {
            let (mut channel, parallel_setup) = self.sample_channel(to).await?;
            let reply = transact(&mut channel, &Request::Sample(query)).await?;
            Ok((reply, parallel_setup))
        })
        .await
        .map_err(|_| bad("sample timed out"))?
    }

    // The supervisor can remove a forwarding path as soon as commit updates
    // the signed head. Authenticate while it still exists. The entire batch,
    // including unreachable peers, shares a single short setup budget.
    pub async fn prepare_retirements(&self, decision: &Decision) -> Result<Retirements> {
        let mut prepared = Retirements::default();
        for d in &self.plan.devices {
            if decision
                .plan()
                .get(&d.id)
                .is_none_or(|new| new.public != d.public)
            {
                prepared.0.insert(d.id.clone(), (d.incarnation, None));
            }
        }
        if prepared.0.is_empty() {
            return Ok(prepared);
        }
        // Never hold the store lock over network I/O or send a proposal
        // before it has both a valid quorum certificate and a durable copy.
        Store::open(&self.dir)?.verify_next(decision)?;
        let mut pending = JoinSet::new();
        let permits = Arc::new(Semaphore::new(16));
        let ctx = Arc::new(self.clone());
        for who in prepared.0.keys().filter(|id| **id != self.local.id) {
            let who = who.clone();
            let ctx = ctx.clone();
            let permits = permits.clone();
            pending.spawn(async move {
                let _permit = permits.acquire_owned().await.ok()?;
                let channel = ctx.connect(&who, ctx.endpoint(&who).ok()?).await.ok()?;
                Some((who, channel))
            });
        }
        let _ = timeout(RETIREMENT_SETUP, async {
            while let Some(result) = pending.join_next().await {
                if let Ok(Some((who, channel))) = result
                    && let Some((_, target)) = prepared.0.get_mut(&who)
                {
                    *target = Some(channel);
                }
            }
        })
        .await;
        Ok(prepared)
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
        let request_timeout = request_timeout(&request);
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
                let reply = timeout(request_timeout, ctx.send(&to, req))
                    .await
                    .ok()?
                    .ok()?;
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
    // Send the length and the small control message together. A separate
    // four-byte TLS write can leave the body waiting for a delayed ACK.
    let mut frame = vec![0; 4];
    serde_json::to_writer(&mut frame, data)?;
    let size = frame.len() - 4;
    if size > LIMIT {
        return Err(bad("network message too large"));
    }
    frame[..4].copy_from_slice(&(size as u32).to_be_bytes());
    s.write_all(&frame).await?;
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
                Ok(Reply::Retired(retirement::issue(&s)?))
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
    socket.set_nodelay(true)?;
    let (mut s, ctx, from, request) = timeout(TIMEOUT, async {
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
        let from = peer.id.clone();
        let b = ctx.binding(&from, &ctx.local.id)?;
        let mut s = tls::handshake(socket, false, &b, ctx.local.secret.clone()).await?;
        let request = read_frame(&mut s).await?;
        Ok::<_, std::io::Error>((s, ctx, from, request))
    })
    .await
    .map_err(|_| bad("network handshake timed out"))??;
    let draining = match &request {
        Request::Push(decision) if !ctx.local.registered(decision.plan()) => {
            retirement::hold_forward(dir)
        }
        _ => None,
    };
    let reply = timeout(
        request_timeout(&request),
        tokio::task::spawn_blocking(move || handle(&ctx, &from, request)),
    )
    .await
    .map_err(|_| bad("network handler timed out"))?
    .map_err(|_| bad("network handler stopped"))??;
    timeout(TIMEOUT, write_frame(&mut s, &reply))
        .await
        .map_err(|_| bad("network response timed out"))??;
    if draining.is_some() && matches!(reply, Reply::Retired(_)) {
        // Give the application-level receipt a chance to reach the requester
        // before tearing down its userspace TCP forward. Never parse a second
        // request. Receipt acceptance still requires the remote signature.
        let _ = timeout(retirement::DRAIN, s.read_u8()).await;
    }
    timeout(TIMEOUT, s.shutdown())
        .await
        .map_err(|_| bad("network close timed out"))?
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
                    drop(listener);
                    let _ = timeout(retirement::DRAIN, async {
                        while retirement::draining(dir) {
                            sleep(Duration::from_millis(10)).await;
                        }
                    }).await;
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
                        let _ = incoming(&path, socket).await;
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

    async fn sample_pair() -> (Fixture, PathBuf, PathBuf, TcpListener) {
        let mut lab = Fixture::sized(2, 1, &["host1", "host2"]);
        let target = lab.peers.pop().unwrap().path;
        let source = lab.peers.pop().unwrap().path;
        sample::allow(&target, "host1", "60").unwrap();
        loop {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            if (1026..=65282).contains(&port) {
                write_json(&source.join("forward-base.json"), &(port - 2)).unwrap();
                return (lab, source, target, listener);
            }
        }
    }

    #[tokio::test]
    async fn slow_sample_handshake_sends_a_frame_only_on_the_winning_channel() {
        for extra_fails in [false, true] {
            let (_lab, source, target, listener) = sample_pair().await;
            let server = async {
                let (first, _) = listener.accept().await.unwrap();
                // Keep the first handshake pending until a second TCP
                // connection arrives. Neither stream has received a reply.
                let (second, _) = listener.accept().await.unwrap();
                let winner = if extra_fails {
                    drop(second);
                    first
                } else {
                    // The first handshake has no server response and cannot
                    // possibly carry a request. Check that the client closes it.
                    let mut stalled = first;
                    incoming(&target, second).await.unwrap();
                    let mut bytes = Vec::new();
                    stalled.read_to_end(&mut bytes).await.unwrap();
                    assert!(bytes.len() > 32);
                    return;
                };
                incoming(&target, winner).await.unwrap();
            };
            let (result, _) = timeout(TIMEOUT, async {
                tokio::join!(sample::read_sample(&source, "host2"), server)
            })
            .await
            .unwrap();
            let result = result.unwrap();
            let attempt: Value = decode(&source.join("last-sample-attempt.json")).unwrap();
            assert_eq!(attempt["parallel_setup"], true);
            assert_eq!(attempt["realigned"], false);
            assert_eq!(attempt["request_id"], result["request_id"]);
            assert_eq!(
                result,
                decode::<Value>(&target.join("last-sample-received.json")).unwrap()
            );
        }
    }

    #[tokio::test]
    async fn lost_reply_after_execution_never_replays_a_sample() {
        let (_lab, source, target, listener) = sample_pair().await;
        let server = async {
            let (mut socket, _) = listener.accept().await.unwrap();
            let ctx = Context::new(&Store::open(&target).unwrap()).unwrap();
            let binding = ctx.binding("host1", "host2").unwrap();
            let mut hint = [0; 32];
            socket.read_exact(&mut hint).await.unwrap();
            assert_eq!(hint, selector(&binding.source));
            let mut channel = tls::handshake(socket, false, &binding, ctx.local.secret.clone())
                .await
                .unwrap();
            let request = read_frame(&mut channel).await.unwrap();
            assert!(matches!(
                handle(&ctx, "host1", request).unwrap(),
                Reply::Sample(_)
            ));
            // Hold the reply beyond the setup delay and then lose it.
            sleep(SAMPLE_SETUP_DELAY + Duration::from_millis(50)).await;
            drop(channel);
        };
        let (result, _) = timeout(TIMEOUT, async {
            tokio::join!(sample::read_sample(&source, "host2"), server)
        })
        .await
        .unwrap();
        assert!(result.is_err());
        assert!(
            timeout(Duration::from_millis(30), listener.accept())
                .await
                .is_err()
        );
        let attempt: Value = decode(&source.join("last-sample-attempt.json")).unwrap();
        let received: Value = decode(&target.join("last-sample-received.json")).unwrap();
        assert_eq!(attempt["request_id"], received["request_id"]);
        assert_eq!(attempt["outcome"], "unconfirmed");
        assert!(!source.join("last-sample-sent.json").exists());
    }

    #[tokio::test]
    async fn retirement_uses_the_last_authenticated_path_and_counts_only_a_reply() {
        for answer in [true, false] {
            // No other members: a broadcast must not dial adjacent ephemeral
            // ports belonging to parallel tests or unrelated applications.
            let mut lab = Fixture::sized(2, 1, &["host1"]);
            let mut next = lab.next();
            let retired = next.devices.pop().unwrap();
            let invalid = lab.signed(next.clone(), &[]);
            let decision = lab.signed(next, &[0]);
            let peer = lab.peers.pop().unwrap().path;
            let proposer = lab.peers.remove(0);
            let mut ctx = Context::new(&proposer).unwrap();
            drop(proposer);
            let listener = loop {
                let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let port = socket.local_addr().unwrap().port();
                if (1026..=65282).contains(&port) {
                    ctx.forwards = Some(port - 2);
                    break socket;
                }
            };
            assert!(ctx.prepare_retirements(&invalid).await.is_err());
            let remote = async {
                let (socket, _) = listener.accept().await.unwrap();
                // Only this one path can carry the certificate. No later
                // connection is possible. Commit must not precede the dial.
                drop(listener);
                assert_eq!(Store::open(&ctx.dir).unwrap().state.head.version, 1);
                if answer {
                    incoming(&peer, socket).await.unwrap();
                } else {
                    // A silent peer cannot indefinitely delay the decision.
                    sleep(RETIREMENT_SETUP + Duration::from_millis(100)).await;
                    drop(socket);
                }
            };
            let (result, _) = timeout(Duration::from_secs(3), async {
                tokio::join!(commit_and_broadcast(&ctx, decision), remote)
            })
            .await
            .unwrap();
            let (result, duplicate) = result.unwrap();
            assert!(!duplicate);
            assert_eq!(result["head"]["version"], 2);
            assert_eq!(result["revocation_proven"], false);
            assert_eq!(
                result["retirement_delivery"],
                json!([{
                    "device":retired.id, "incarnation":retired.incarnation,
                    "state":if answer { "acknowledged" } else { "unconfirmed" }
                }])
            );
            let receiver = Store::open(&peer).unwrap();
            assert_eq!(receiver.participant().is_err(), answer);
            assert!(
                !result["saved"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(retired.id))
            );
        }
    }

    // Built into the test executable only. tests/node_package.py supplies
    // fresh, isolated membership directories; the installed receiver is the
    // unmodified signed package. No production command can pause a handshake.
    #[tokio::test]
    #[ignore = "requires two installed nodes from tests/node_package.py"]
    async fn held_package_session() {
        use std::{fs, io::ErrorKind};
        let root = PathBuf::from(std::env::var_os("CP_SESSION_TEST").unwrap());
        let target = std::env::var("CP_SESSION_TARGET").unwrap();
        let ctx = Context::new(&Store::open(&root.join("device/network")).unwrap()).unwrap();
        // Use the same signed endpoint and TLS selection as a normal request.
        let endpoint = ctx.endpoint(&target).unwrap();
        let mut channel = ctx.connect(&target, endpoint).await.unwrap();
        let request_id = std::env::var("CP_SESSION_REQUEST").unwrap();
        let query = serde_json::from_value(
            json!({"head":Head::of(&ctx.plan).unwrap(), "request_id":request_id}),
        )
        .unwrap();
        fs::write(root.join("held-ready"), b"ready").unwrap();
        let response = timeout(Duration::from_secs(3), async {
            while !root.join("held-send").try_exists().unwrap() {
                sleep(Duration::from_millis(5)).await;
            }
            write_frame(&mut channel, &Request::Sample(query)).await?;
            read_frame::<Reply>(&mut channel).await
        })
        .await
        .expect("a timeout does not prove revocation");
        let result = match response {
            Ok(Reply::Denied) => "denied",
            Ok(Reply::Sample(_)) => "sample",
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::UnexpectedEof
                        | ErrorKind::BrokenPipe
                        | ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                ) =>
            {
                "closed"
            }
            _ => panic!("missing conclusive reply or transport closure"),
        };
        fs::write(root.join("held-result"), result).unwrap();
    }

    // Real TLS and a local forward. Pause signed delivery to one participant
    // until the receiver has answered the first frame. The two endpoints
    // must finish one logical read and write exactly one matching receipt.
    #[tokio::test]
    async fn one_sample_survives_either_order_of_unrelated_retirement() {
        for source_first in [false, true] {
            let mut lab = Fixture::with_publishers(&["host4", "host5"]);
            let mut next = lab.next();
            next.devices.pop();
            let removal = lab.signed(next, &[0, 1]);
            let mut dst = lab.peers.remove(4);
            let mut src = lab.peers.remove(3);
            if source_first {
                src.commit(removal.clone()).unwrap();
            } else {
                dst.commit(removal.clone()).unwrap();
            }
            let source = src.path.clone();
            let target = dst.path.clone();
            drop(src);
            drop(dst);
            let listener = loop {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let port = listener.local_addr().unwrap().port();
                if (1029..=65285).contains(&port) {
                    write_json(&source.join("forward-base.json"), &(port - 5)).unwrap();
                    break listener;
                }
            };
            sample::allow(&target, "host4", "60").unwrap();
            let attempt = source.join("last-sample-attempt.json");
            let received = target.join("last-sample-received.json");
            let run = async {
                let client = sample::read_sample(&source, "host5");
                let server = async {
                    let (socket, _) = listener.accept().await.unwrap();
                    let initial: Value = decode(&attempt).unwrap();
                    incoming(&target, socket).await.unwrap();
                    assert!(!received.exists());
                    // The pair must synchronize the missing decision without
                    // any other service. Push yields a stored receipt directly.
                    for _ in 0..if source_first { 2 } else { 3 } {
                        let (socket, _) = listener.accept().await.unwrap();
                        incoming(&target, socket).await.unwrap();
                    }
                    initial
                };
                tokio::join!(client, server)
            };
            let (result, initial) = timeout(Duration::from_secs(6), run).await.unwrap();
            let result = result.unwrap();
            let final_attempt: Value = decode(&attempt).unwrap();
            assert_eq!(result["request_id"], initial["request_id"]);
            assert_eq!(result["head"]["version"], 2);
            assert_eq!(result, decode::<Value>(&received).unwrap());
            assert_eq!(final_attempt["realigned"], true);
            assert_eq!(final_attempt["outcome"], "confirmed");
        }
    }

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
