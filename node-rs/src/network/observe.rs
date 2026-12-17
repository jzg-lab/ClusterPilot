//! Optional local observer. Fixed peer, publisher and local forwarding queries.
//! EasyTier's 'node' output can include its private configuration.
use super::*;
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    io::Read,
    net::Ipv4Addr,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observer {
    cli: PathBuf,
    portal: u16,
}

pub(super) fn configure(dir: &Path, cli: &str, port: &str) -> Result<Value> {
    let path = Path::new(cli);
    let portal = port
        .parse::<u16>()
        .map_err(|_| bad("invalid local RPC port"))?;
    if !path.is_absolute() || !path.is_file() || portal == 0 {
        return Err(bad("supply the absolute local EasyTier CLI path and port"));
    }
    let s = Store::open(dir)?;
    s.participant()?;
    let observer = Observer {
        cli: path.to_owned(),
        portal,
    };
    observer.local(s.plan()?.device(&s.local.id)?)?;
    write_json(&dir.join("observer.json"), &observer)?;
    Ok(json!({"device":s.local.id,"observer_enabled":true}))
}

#[derive(Deserialize)]
struct Peer {
    id: String,
    ipv4: String,
    cost: String,
}
#[derive(Deserialize)]
struct Row {
    route: Option<Route>,
    peer: Option<Direct>,
}
#[derive(Deserialize)]
struct Route {
    peer_id: u32,
    ipv4_addr: Option<Address>,
    cost: u32,
    next_hop_peer_id: u32,
    hostname: String,
}
#[derive(Deserialize)]
struct Address {
    address: Number,
}
#[derive(Deserialize)]
struct Number {
    addr: u32,
}
#[derive(Deserialize)]
struct Direct {
    peer_id: u32,
    conns: Vec<Connection>,
}
#[derive(Deserialize)]
struct Connection {
    my_peer_id: u32,
    peer_id: u32,
    is_closed: bool,
    network_name: String,
    noise_local_static_pubkey: Vec<u8>,
    noise_remote_static_pubkey: Vec<u8>,
    secure_auth_level: i32,
    tunnel: Option<Tunnel>,
}
#[derive(Deserialize)]
struct Tunnel {
    remote_addr: Option<Endpoint>,
}
#[derive(Deserialize)]
struct Endpoint {
    url: String,
}

fn unique<T>(mut values: impl Iterator<Item = T>) -> Result<T> {
    values
        .next()
        .filter(|_| values.next().is_none())
        .ok_or_else(|| bad("missing or ambiguous peer path"))
}
enum Query {
    Peers,
    Routes,
    Credentials,
}
const OBSERVER_TIMEOUT: Duration = Duration::from_secs(6);
pub(super) const PUBLICATION_WINDOW: Duration = Duration::from_secs(10);
pub(super) const OBSERVATION_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const PATH_PROOF_WINDOW: Duration = Duration::from_secs(25);

impl Observer {
    fn rpc<T: serde::de::DeserializeOwned>(&self, query: Query) -> Result<T> {
        let raw = self.run(match query {
            Query::Peers => &["peer"][..],
            Query::Routes => &["-v", "peer"][..],
            Query::Credentials => &["credential", "list"][..],
        })?;
        serde_json::from_slice(&raw).map_err(|_| bad("unsupported EasyTier peer format"))
    }
    pub(super) fn run(&self, args: &[&str]) -> Result<Vec<u8>> {
        let mut cmd = Command::new(&self.cli);
        cmd.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C")
            .args(["-p", &format!("127.0.0.1:{}", self.portal), "-o", "json"]);
        cmd.args(args);
        let mut child = cmd
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let pipe = child
            .stdout
            .take()
            .ok_or_else(|| bad("missing CLI output"))?;
        let reader = std::thread::spawn(move || {
            let mut raw = Vec::new();
            pipe.take(1024 * 1024 + 1).read_to_end(&mut raw)?;
            Ok::<_, std::io::Error>(raw)
        });
        let until = Instant::now() + OBSERVER_TIMEOUT;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() > until {
                let _ = child.kill();
                let _ = child.wait();
                return Err(bad(&format!(
                    "observer timeout for EasyTier query {} after {} ms",
                    args.join(" "),
                    OBSERVER_TIMEOUT.as_millis()
                )));
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let raw = reader.join().map_err(|_| bad("observer interrupted"))??;
        if !status.success() || raw.len() > 1024 * 1024 {
            return Err(bad(&format!(
                "invalid local RPC result for EasyTier query {} (exit_code={:?}, output_bytes={})",
                args.join(" "),
                status.code(),
                raw.len()
            )));
        }
        Ok(raw)
    }
    pub(super) fn local(&self, local: &Device) -> Result<u32> {
        let peers: Vec<Peer> = self.rpc(Query::Peers)?;
        let this = unique(peers.iter().filter(|p| p.cost == "Local"))?;
        if this.ipv4 != local.ipv4.to_string()
            || peers.iter().filter(|p| p.ipv4 == this.ipv4).count() != 1
        {
            return Err(bad("local address differs from approved device"));
        }
        this.id
            .parse::<u32>()
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| bad("invalid local peer ID"))
    }
}

// This only describes discovery. It does not assert that a device in a
// route table holds a key, or that a relay can deliver a service request.
pub(super) fn discovery(dir: &Path) -> Result<Value> {
    let ctx = Context::new(&Store::open(dir)?)?;
    let p = &ctx.plan;
    p.live(crate::now())?;
    let observer: Observer = decode(&dir.join("observer.json"))?;
    let me = p.device(&ctx.local.id)?;
    let local = observer.local(me)?;
    let routes: Vec<Row> = observer.rpc(Query::Routes)?;
    let mut visible = BTreeSet::new();
    let mut contacts = BTreeSet::new();
    for row in &routes {
        let Some(r) = &row.route else { continue };
        if r.peer_id == local {
            continue;
        }
        if let Some(address) = &r.ipv4_addr {
            let ip = Ipv4Addr::from(address.address.addr);
            if let Some(d) = p.get(&r.hostname)
                && d.id != me.id
                && d.ipv4 == ip
            {
                visible.insert(&d.id);
            }
        }
        if let Some(peer) = &row.peer {
            for connection in &peer.conns {
                if connection.is_closed
                    || connection.my_peer_id != local
                    || connection.secure_auth_level <= 0
                {
                    continue;
                }
                if let Some(addr) = connection
                    .tunnel
                    .as_ref()
                    .and_then(|t| t.remote_addr.as_ref())
                    && let Some(contact) = p
                        .contacts
                        .iter()
                        .find(|c| addr.url == format!("tcp://{}", c.endpoint))
                {
                    contacts.insert(&contact.id);
                }
            }
        }
    }
    if local != observer.local(me)? || Store::open(dir)?.participant()? != p {
        return Err(bad("local observation changed during discovery"));
    }
    Ok(json!({"head":Head::of(p)?, "observed_unix":crate::now(),
        "member_routes":visible,"contact_sessions":contacts,"identity_verified":false}))
}

fn credential(d: &Device) -> Result<[u8; 32]> {
    let m = d
        .credential
        .as_ref()
        .filter(|c| c.expiry_unix > crate::now())
        .ok_or_else(|| bad("active network credential required"))?;
    key(&m.pubkey)
}

fn evidence(p: &Plan, from: &str, to: &str, me: u32, rows: &[Row]) -> Result<(String, String)> {
    let own = credential(p.device(from)?)?;
    let other = p.device(to)?;
    let remote = credential(other)?;
    let routes = || {
        rows.iter()
            .filter_map(|row| row.route.as_ref().map(|r| (row, r)))
    };
    let (_, route) = unique(routes().filter(|(_, r)| {
        r.ipv4_addr
            .as_ref()
            .is_some_and(|x| Ipv4Addr::from(x.address.addr) == other.ipv4)
    }))?;
    let theirs = route.peer_id;
    let hop = route.next_hop_peer_id;
    if theirs == me
        || theirs == 0
        || hop == 0
        || hop == me
        || route.hostname != to
        || routes().filter(|(_, r)| r.peer_id == theirs).count() != 1
    {
        return Err(bad("inconsistent runtime route"));
    }
    let (row, adjacent) = unique(routes().filter(|(_, r)| r.peer_id == hop))?;
    let direct = row
        .peer
        .as_ref()
        .filter(|v| v.peer_id == hop && adjacent.cost == 1)
        .ok_or_else(|| bad("no direct neighbor for next hop"))?;
    let relay = match route.cost {
        1 if hop == theirs => None,
        2 if hop != theirs => Some(unique(p.contacts.iter().filter(|c| {
            if c.relay_only {
                adjacent.hostname == format!("PublicServer_{}", c.id)
                    && adjacent.ipv4_addr.is_none()
            } else {
                adjacent.hostname == c.id
                    && p.get(&c.id).is_some_and(|d| {
                        adjacent
                            .ipv4_addr
                            .as_ref()
                            .is_some_and(|a| Ipv4Addr::from(a.address.addr) == d.ipv4)
                    })
            }
        }))?),
        _ => return Err(bad("unconfirmed direct or one-relay path")),
    };
    let mut matched = None;
    for c in direct.conns.iter().filter(|c| !c.is_closed) {
        if c.my_peer_id != me
            || c.peer_id != hop
            || c.secure_auth_level <= 0
            || c.noise_local_static_pubkey != own
            || c.noise_remote_static_pubkey.len() != 32
        {
            return Err(bad(
                "EasyTier handshake differs from approved local credential",
            ));
        }
        let adjacent_key = &c.noise_remote_static_pubkey;
        if adjacent_key.iter().all(|v| *v == 0) || matched.is_some_and(|k| k != adjacent_key) {
            return Err(bad("ambiguous neighbor identity"));
        }
        if let Some(contact) = relay {
            let addr = c.tunnel.as_ref().and_then(|t| t.remote_addr.as_ref());
            if addr.is_none_or(|a| a.url != format!("tcp://{}", contact.endpoint))
                || (!contact.relay_only && c.network_name != p.network)
            {
                return Err(bad("unconfirmed contact address"));
            }
        } else if c.network_name != p.network || *adjacent_key != remote {
            return Err(bad("unconfirmed direct credential"));
        }
        matched = Some(adjacent_key);
    }
    let adjacent_key = matched.ok_or_else(|| bad("missing open handshake"))?;
    let mut pair = [(from, me), (to, theirs)];
    pair.sort();
    let via = relay.map_or("direct", |c| c.id.as_str()).to_string();
    let middle = relay.map(|_| (hop, adjacent_key));
    Ok((via, digest("path", &(p.digest()?, pair, middle))?))
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Challenge {
    pub head: Head,
    pub nonce: String,
}
impl Challenge {
    fn new(plan: &Plan) -> Result<Self> {
        let mut nonce = [0u8; 32];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| bad("randomness unavailable"))?;
        Ok(Self {
            head: Head::of(plan)?,
            nonce: STANDARD.encode(nonce),
        })
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proof {
    via: String,
    binding: String,
    signature: String,
}

// Match the running ET metadata against the signed projection on the
// publisher itself. Never forward RPC rows, keys or addresses to a manager.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Publication {
    at: i64,
    file_matches: bool,
    metadata_matches: bool,
    signature: String,
}

fn inspect_publication(ctx: &Context) -> Result<(i64, bool, bool)> {
    let p = &ctx.plan;
    let id = &ctx.local.id;
    if !p.publisher(id) {
        return Err(bad("not an appointed publisher"));
    }
    let before = crate::now();
    p.live(before)?;
    let observer: Observer = decode(&ctx.dir.join("observer.json"))?;
    let me = p.device(id)?;
    let instance = observer.local(me)?;
    let rows: crate::membership::RuntimeList = observer.rpc(Query::Credentials)?;
    if observer.local(me)? != instance {
        return Err(bad("publisher restarted while sampling"));
    }
    let s = Store::open(&ctx.dir)?;
    let at = crate::now();
    let policy = p.policy();
    p.live(at)?;
    if s.participant()? != p || at < before || policy.projection(before) != policy.projection(at) {
        return Err(bad("publication changed while sampling"));
    }
    let file_matches = s.project(true).is_ok();
    let metadata_matches = rows.matches(&policy, at);
    Ok((at, file_matches, metadata_matches))
}

pub(super) fn check_local_publication(dir: &Path) -> Result<Value> {
    let ctx = Context::new(&Store::open(dir)?)?;
    let (at, file, metadata) = inspect_publication(&ctx)?;
    if !file || !metadata {
        return Err(bad("running publisher differs from approved projection"));
    }
    Ok(json!({"at_unix":at,"head":Head::of(&ctx.plan)?,"metadata_matches":true}))
}

pub(super) fn publication(ctx: &Context, from: &str, c: &Challenge) -> Result<Publication> {
    let p = &ctx.plan;
    let id = &ctx.local.id;
    if !p.manager(from) || c.head != Head::of(p)? || key(&c.nonce).is_err() {
        return Err(bad("invalid publication challenge"));
    }
    let (at, file_matches, metadata_matches) = inspect_publication(ctx)?;
    let signature = ctx.local.sign(
        "publication",
        &(c, from, id, at, file_matches, metadata_matches),
    )?;
    Ok(Publication {
        at,
        file_matches,
        metadata_matches,
        signature,
    })
}

impl Publication {
    fn check(&self, ctx: &Context, c: &Challenge, id: &str, now: i64) -> Result<()> {
        let p = &ctx.plan;
        let policy = p.policy();
        if !p.publisher(id)
            || self.at < p.issued_unix
            || self.at > now + 5
            || now - self.at > PUBLICATION_WINDOW.as_secs() as i64
            || self.at >= p.expires_unix
            || policy.projection(self.at) != policy.projection(now)
        {
            return Err(bad("stale publisher observation"));
        }
        verify(
            &p.device(id)?.public,
            "publication",
            &(
                c,
                &ctx.local.id,
                id,
                self.at,
                self.file_matches,
                self.metadata_matches,
            ),
            &self.signature,
        )
    }
}

pub(super) async fn publications(dir: &Path) -> Result<Value> {
    let ctx = Context::new(&Store::open(dir)?)?;
    let p = &ctx.plan;
    if !p.manager(&ctx.local.id) {
        return Err(bad("only a current manager can check publishers"));
    }
    p.live(crate::now())?;
    let c = Challenge::new(p)?;
    let start = Instant::now();
    let replies = ctx
        .exchange(p.publishers.clone(), Request::Publication(c.clone()))
        .await;
    let s = Store::open(dir)?;
    let now = crate::now();
    if s.participant()? != p {
        return Err(bad("decision changed during publisher check"));
    }
    p.live(now)?;
    let mut reports = std::collections::BTreeMap::new();
    let mut matched = 0;
    for id in &p.publishers {
        let mut report = json!({"status":"unconfirmed"});
        if let Some((_, Reply::Publication(r))) = replies.iter().find(|(who, _)| who == id)
            && start.elapsed() <= PUBLICATION_WINDOW
            && r.check(&ctx, &c, id, now).is_ok()
        {
            let ok = r.file_matches && r.metadata_matches;
            matched += usize::from(ok);
            report = json!({"status":if ok {"match"} else {"mismatch"},
                "observed_unix":r.at, "file_matches":r.file_matches,
                "runtime_metadata_matches":r.metadata_matches});
        }
        reports.insert(id, report);
    }
    Ok(json!({"head":c.head,"publishers":reports,
        "all_metadata_match":matched > 0 && matched == p.publishers.len(),
        "public_keys_verified_by_rpc":false,"revocation_proven":false}))
}

// An address can be reassigned and a relay does not prove which end key
// spoke. Report exactly what the local runtime can still see. Never infer
// global revocation from one quiet observer or from an expired timestamp.
pub(super) fn retirement(dir: &Path, who: &str, generation: u64) -> Result<Value> {
    let (ctx, previous, until, signed_receipt) = {
        let s = Store::open(dir)?;
        let ctx = Context::new(&s)?;
        if ctx
            .plan
            .get(who)
            .is_some_and(|d| d.incarnation == generation)
        {
            return Err(bad("device generation is still enrolled"));
        }
        let mut previous = None;
        let mut until = 0;
        for item in &s.chain {
            let p = item.plan();
            if let Some(d) = p.get(who).filter(|d| d.incarnation == generation)
                && let Some(m) = &d.credential
            {
                until = until.max(m.expiry_unix.min(p.expires_unix));
                previous = Some(d.clone());
            }
        }
        (
            ctx,
            previous.ok_or_else(|| bad("no prior member publication for that generation"))?,
            until,
            retirement::saved(&s, who, generation)?,
        )
    };
    let old_key = key(&previous
        .credential
        .as_ref()
        .ok_or_else(|| bad("missing retired credential"))?
        .pubkey)?;
    let local = ctx.plan.device(&ctx.local.id)?;
    let observer: Observer = decode(&dir.join("observer.json"))?;
    let this = observer.local(local)?;
    let rows: Vec<Row> = observer.rpc(Query::Routes)?;
    let mut address = false;
    let mut handshake = false;
    for row in rows {
        address |= row
            .route
            .as_ref()
            .and_then(|r| r.ipv4_addr.as_ref())
            .is_some_and(|a| Ipv4Addr::from(a.address.addr) == previous.ipv4);
        if let Some(peer) = row.peer {
            for connection in peer.conns {
                if !connection.is_closed
                    && connection.my_peer_id == this
                    && connection.noise_remote_static_pubkey == old_key
                {
                    handshake = true;
                }
            }
        }
    }
    if observer.local(local)? != this || Store::open(dir)?.participant()? != &ctx.plan {
        return Err(bad("observer changed during retirement sample"));
    }
    let assigned = ctx.plan.devices.iter().any(|d| d.ipv4 == previous.ipv4);
    let finding = if handshake {
        "retired_key_visible"
    } else if assigned {
        "address_reassigned"
    } else if address {
        "previous_address_visible"
    } else {
        "not_observed"
    };
    let now = crate::now();
    Ok(
        json!({"device":who,"incarnation":generation,"observer":ctx.local.id,
        "head":Head::of(&ctx.plan)?,"observed_unix":now,"finding":finding,
        "last_grant_expires_unix":until,"previous_grant_expired":now>=until,
        "signed_receipt":signed_receipt.map(|r| json!({"decided":r.stored,"at_unix":r.at_unix})),
        "revocation_proven":false}),
    )
}

pub(super) fn sample(ctx: &Context, other: &str, c: &Challenge) -> Result<Proof> {
    if Head::of(&ctx.plan)? != c.head || key(&c.nonce).is_err() || other == ctx.local.id {
        return Err(bad("invalid observation challenge"));
    }
    ctx.plan.live(crate::now())?;
    let observer: Observer = decode(&ctx.dir.join("observer.json"))?;
    let device = ctx.plan.device(&ctx.local.id)?;
    let start = observer.local(device)?;
    let rows: Vec<Row> = observer.rpc(Query::Routes)?;
    let (via, binding) = evidence(&ctx.plan, &ctx.local.id, other, start, &rows)?;
    // `evidence` binds every accepted direct connection to this peer ID, so
    // the route response also detects a changed local instance without a
    // second EasyTier CLI round trip.
    if Store::open(&ctx.dir)?.participant()? != &ctx.plan {
        return Err(bad("membership changed during runtime observation"));
    }
    let signature = ctx
        .local
        .sign("path-proof", &(c, &ctx.local.id, other, &via, &binding))?;
    Ok(Proof {
        via,
        binding,
        signature,
    })
}

pub(super) async fn probe(dir: &Path, to: &str) -> Result<Value> {
    let start = Instant::now();
    let ctx = Context::new(&Store::open(dir)?)?;
    let c = Challenge::new(&ctx.plan)?;
    let from = &ctx.local.id;
    let remote = ctx.plan.device(to)?;
    let first = sample(&ctx, to, &c)?;
    let reply = tokio::time::timeout(
        OBSERVATION_REQUEST_TIMEOUT,
        ctx.send(to, Request::Observe(c.clone())),
    )
    .await
    .map_err(|_| bad("remote path observation timed out"))??;
    let Reply::Observed(proof) = reply else {
        return Err(bad("remote device did not return a path proof"));
    };
    verify(
        &remote.public,
        "path-proof",
        &(&c, to, from, &proof.via, &proof.binding),
        &proof.signature,
    )?;
    let last = sample(&ctx, to, &c)?;
    if start.elapsed() > PATH_PROOF_WINDOW {
        return Err(bad("peer observations expired"));
    }
    if first.binding != last.binding
        || last.binding != proof.binding
        || first.via != last.via
        || last.via != proof.via
    {
        return Err(bad("peer observations disagree"));
    }
    Ok(
        json!({"from":from,"to":to,"via":last.via,"head":c.head,"binding":last.binding,
        "both_credentials_observed":true,"service_verified":false}),
    )
}
