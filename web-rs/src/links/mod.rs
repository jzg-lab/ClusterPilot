//! Narrow compatibility client for the original signed links and roster
//! protocols. It has no management vote or access to service credentials.
use crate::{
    gateway::{atomic, random, read, sha},
    mesh::{exit::*, roster::*, *},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap as Map,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    net::Ipv4Addr,
    os::unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    time::{sleep, timeout},
};
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};
use zeroize::Zeroizing;
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_lifecycle;
#[cfg(target_os = "macos")]
mod mac_lifecycle;
mod observe;
mod physical;
pub mod relay;
pub mod standby;
use observe::Cli;
const SOCKET: &str = "/run/clusterpilot-link-local/observe.sock";
pub(crate) const ORIGIN: &str = "https://cluster.aglearn.ai";

pub(crate) fn client() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(6))
        .pool_idle_timeout(Duration::from_secs(45))
}
pub(crate) async fn post<T: Serialize + DeserializeOwned>(
    c: &reqwest::Client,
    path: &str,
    data: &impl Serialize,
    limit: usize,
) -> io::Result<T> {
    let mut res = c
        .post(format!("{ORIGIN}{path}"))
        .header("content-type", "application/json")
        .body(encode(data)?)
        .send()
        .await
        .map_err(|_| bad())?;
    if res.status() != 200 || res.content_length().is_some_and(|n| n > limit as u64) {
        return Err(bad());
    }
    let mut raw = vec![];
    while let Some(buf) = res.chunk().await.map_err(|_| bad())? {
        if raw.len() + buf.len() > limit {
            return Err(bad());
        }
        raw.extend_from_slice(&buf)
    }
    decode(&raw, limit)
}
pub(crate) fn exclusive(path: &str, data: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(data)?;
    f.sync_all()?;
    File::open(".")?.sync_all()
}
fn input<T: DeserializeOwned + Serialize>(limit: usize) -> io::Result<T> {
    let mut raw = vec![];
    io::stdin().take(limit as u64 + 1).read_to_end(&mut raw)?;
    decode(&raw, limit)
}
fn output(v: &impl Serialize) -> io::Result<()> {
    let mut out = encode(v)?;
    out.push(b'\n');
    io::stdout().write_all(&out)
}
fn seed(name: &str) -> io::Result<Ed25519KeyPair> {
    let bytes = Zeroizing::new(read(Path::new(name), 32, 0o077)?);
    Ed25519KeyPair::from_seed_unchecked(&bytes).map_err(|_| bad())
}
fn member(create: bool) -> io::Result<()> {
    if fs::metadata(".")?.permissions().mode() & 0o077 != 0 {
        return Err(bad());
    }
    let path = "member.credential";
    if create {
        exclusive(path, STANDARD.encode(random::<32>()?).as_bytes())?
    }
    let encoded = Zeroizing::new(read(Path::new(path), 64, 0o077)?);
    let secret: [u8; 32] = STANDARD
        .decode(&*encoded)
        .map_err(|_| bad())?
        .try_into()
        .map_err(|_| bad())?;
    output(&serde_json::json!({"pubkey":STANDARD.encode(x25519(secret,X25519_BASEPOINT_BYTES))}))
}
fn proof() -> io::Result<()> {
    let t = Topology::pilot();
    let keys: Map<String, String> = file(
        Path::new("/etc/clusterpilot/links-registry.json"),
        8192,
        false,
    )?;
    let p: Packet<Report> = input(8192)?;
    let r = &p.report;
    if r.node != t.config.admission_source
        || r.boot.len() != 24
        || r.admission.is_empty()
        || !t.verify(&p, &r.boot, keys.get(&r.node).ok_or_else(bad)?, now())
    {
        return Err(bad());
    }
    println!("{} {}", r.admission, r.at_ms / 1000);
    Ok(())
}
fn commitment() -> String {
    let path = Path::new("/run/clusterpilot-admission-source/commitment");
    let meta = match path.symlink_metadata() {
        Ok(v) => v,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return String::new(),
        Err(_) => return "unconfirmed".into(),
    };
    if meta
        .modified()
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|d| d < Duration::from_secs(45))
        && let Ok(raw) = read(path, 64, 0o022)
        && let Ok(text) = String::from_utf8(raw)
        && check_hex(&text, 64)
    {
        return text;
    }
    "unconfirmed".into()
}
async fn roster(args: &[&str]) -> io::Result<()> {
    let lock = File::open(".")?;
    lock.try_lock().map_err(io::Error::from)?;
    if args == ["roster-bootstrap"] {
        let base: Roster = input(65536)?;
        let private = Zeroizing::new(random::<32>()?);
        let key = Ed25519KeyPair::from_seed_unchecked(&*private).map_err(|_| bad())?;
        let pin = Pin {
            network: base.network.clone(),
            controller: base.deployment.controller.clone(),
            authority: STANDARD.encode(key.public_key()),
        };
        let signed = base.sign(&key)?;
        if signed.roster.deployment.generation != 1 || !signed.valid(&pin) {
            return Err(bad());
        }
        #[derive(Serialize)]
        struct Bootstrap<'a> {
            active: &'a Signed,
        }
        exclusive("roster-authority.seed", &*private)?;
        exclusive("roster-pin.json", &encode(&pin)?)?;
        exclusive(
            "roster-state.json",
            &encode(&Bootstrap { active: &signed })?,
        )?;
        return output(&signed);
    }
    let pin: Pin = file(Path::new("roster-pin.json"), 2048, true)?;
    if !pin.valid() {
        return Err(bad());
    }
    if let ["roster-propose", id, domain, public] = args {
        let signed: Signed = input(65536)?;
        if !signed.valid(&pin) || !label(id) || !label(domain) || !valid_key(public) {
            return Err(bad());
        }
        let mut r = signed.roster.clone();
        r.deployment.generation += 1;
        r.deployment.hosts.insert(
            id.to_string(),
            Host {
                incarnation: 1,
                kind: "member".into(),
                domain: domain.to_string(),
            },
        );
        r.report_keys.insert(id.to_string(), public.to_string());
        if !r.extend(&signed.roster) {
            return Err(bad());
        }
        let next = r.sign(&seed("roster-authority.seed")?)?;
        if !next.valid(&pin) {
            return Err(bad());
        }
        return output(&next);
    }
    let key = seed("report.seed")?;
    let public = STANDARD.encode(key.public_key());
    let path = "./roster-local.json";
    if let ["roster-prepare", id, inc] = args {
        let s = Local {
            node: id.to_string(),
            incarnation: inc.parse().map_err(|_| bad())?,
            current: None,
        };
        if !s.matches(&pin, &public) {
            return Err(bad());
        }
        return exclusive(path, &encode(&s)?);
    }
    let mut state: Local = file(Path::new(path), 65536, true)?;
    if !state.matches(&pin, &public) {
        return Err(bad());
    }
    match args {
        ["roster-inspect" | "roster-compare", bin, other] => {
            return observe::inspect(&state, &key, bin, other, args[0] == "roster-compare").await;
        }
        ["roster-sync"] => {
            let http = client().build().map_err(|_| bad())?;
            let mut sent = 0;
            for i in 0..2 {
                let boot: String = post(
                    &http,
                    "/links/v1/roster/challenge",
                    &serde_json::json!({}),
                    1024,
                )
                .await?;
                if boot.len() != 24 {
                    return Err(bad());
                }
                sent = now().max(sent + 1);
                let stored = state
                    .current
                    .as_ref()
                    .map(|v| v.roster.mark())
                    .unwrap_or_default();
                let r = Receipt {
                    network: pin.network.clone(),
                    node: state.node.clone(),
                    incarnation: state.incarnation,
                    boot,
                    at_ms: sent,
                    stored: stored.clone(),
                };
                let received: Signed = post(
                    &http,
                    "/links/v1/roster",
                    &Packet::sign(r, RECEIPT, &key)?,
                    65536,
                )
                .await?;
                if !received.valid(&pin)
                    || state
                        .current
                        .as_ref()
                        .is_some_and(|s| !received.roster.extend(&s.roster))
                {
                    return Err(bad());
                }
                if received.roster.mark() == stored {
                    break;
                }
                state.current = Some(received);
                let data = encode(&state)?;
                if i > 0 || !state.matches(&pin, &public) || data.len() > 65536 {
                    return Err(bad());
                }
                atomic(Path::new(path), &data)?;
            }
        }
        ["roster-local"] => {}
        _ => return Err(bad()),
    }
    let r = state.current.ok_or_else(bad)?.roster;
    let m = r.mark();
    println!(
        "comparison node={} generation={} digest={} members={}",
        state.node,
        m.generation,
        m.digest,
        r.report_keys.len()
    );
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoints {
    role: String,
    primary: Ipv4Addr,
    relay: Ipv4Addr,
}
fn routable(ip: Ipv4Addr) -> bool {
    !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && !ip.is_private()
        && !ip.is_broadcast()
}
impl Endpoints {
    fn load() -> io::Result<Self> {
        let dir = PathBuf::from(std::env::var_os("CREDENTIALS_DIRECTORY").ok_or_else(bad)?);
        if !dir.is_absolute() {
            return Err(bad());
        }
        let path = dir.join("endpoints.json");
        let acl = matches!(
            path.to_str(),
            Some(
                "/run/credentials/clusterpilot-links.service/endpoints.json"
                    | "/run/credentials/clusterpilot-link-local.service/endpoints.json"
            )
        ) && path.symlink_metadata()?.permissions().mode() & 0o777 == 0o440;
        let c: Self = serde_json::from_slice(&read(&path, 2048, if acl { 0o037 } else { 0o077 })?)?;
        if !Topology::pilot().members.contains(&c.role)
            || !routable(c.primary)
            || !routable(c.relay)
            || c.primary == c.relay
        {
            return Err(bad());
        }
        Ok(c)
    }
    fn contacts(&self) -> Map<String, String> {
        let mut m = Map::from([("D".into(), format!("tcp://{}:21776", self.relay))]);
        if self.role != "B" {
            m.insert("B".into(), format!("tcp://{}:11010", self.primary));
        }
        m
    }
    fn port(&self) -> u16 {
        match self.role.as_str() {
            "C" => 17458,
            "Mac" => 17459,
            _ => 15888,
        }
    }
}
async fn preview(root: &str) -> io::Result<Inventory> {
    let catalog: Catalog = input(8192)?;
    let root = Path::new(root);
    if !catalog.valid(&Topology::pilot()) || !root.is_absolute() || root.canonicalize()? != root {
        return Err(bad());
    }
    let dir = root.symlink_metadata()?;
    let path = root.join("inventory.sock");
    let meta = path.symlink_metadata()?;
    if !dir.is_dir()
        || !meta.file_type().is_socket()
        || (dir.permissions().mode() | meta.permissions().mode()) & 0o077 != 0
    {
        return Err(bad());
    }
    let start = now();
    let mut raw = vec![];
    timeout(Duration::from_secs(6), async {
        UnixStream::connect(path)
            .await?
            .take(7900)
            .read_to_end(&mut raw)
            .await
    })
    .await
    .map_err(|_| bad())??;
    let v: Inventory = decode(&raw, 7899)?;
    if v.catalog != catalog.binding()?
        || v.observed_at_ms < start
        || v.free_slots > 1
        || v.free_slots != 0 && (v.draining || !v.accepted.is_empty() || !v.unsettled.is_empty())
    {
        return Err(bad());
    }
    Ok(v)
}
#[cfg(target_os = "linux")]
fn authorized(conn: &UnixStream) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(dir) = fs::symlink_metadata("/run/clusterpilot-links") else {
        return false;
    };
    dir.is_dir()
        && dir.mode() & 0o777 == 0o700
        && !matches!(dir.uid(), 0 | 65534)
        && conn
            .peer_cred()
            .is_ok_and(|c| c.uid() == dir.uid() && c.gid() == dir.gid())
}
#[cfg(not(target_os = "linux"))]
fn authorized(_: &UnixStream) -> bool {
    false
}
async fn local(c: &Endpoints, cli: &Cli<'_>) -> io::Result<()> {
    if !cfg!(target_os = "linux") || !rustix::process::geteuid().is_root() {
        return Err(bad());
    }
    if let Ok(m) = fs::symlink_metadata(SOCKET) {
        if !m.file_type().is_socket() {
            return Err(bad());
        }
        fs::remove_file(SOCKET)?
    }
    let socket = UnixListener::bind(SOCKET)?;
    fs::set_permissions(SOCKET, fs::Permissions::from_mode(0o666))?;
    loop {
        let (mut conn, _) = socket.accept().await?;
        if !authorized(&conn) {
            continue;
        }
        let mut raw = vec![];
        if !matches!(
            timeout(
                Duration::from_secs(1),
                (&mut conn).take(256).read_to_end(&mut raw)
            )
            .await,
            Ok(Ok(_))
        ) {
            continue;
        }
        let Ok(p) = decode::<Policy>(&raw, 255) else {
            continue;
        };
        if !Topology::pilot().allows(&p) {
            continue;
        }
        let _ = timeout(Duration::from_secs(18), async {
            let r = observe::pilot(c, cli, p, true, false).await;
            conn.write_all(&encode(&r)?).await
        })
        .await;
    }
}
async fn remote_observe(c: &Endpoints, p: &Policy) -> io::Result<Report> {
    let mut conn = UnixStream::connect(SOCKET).await?;
    conn.write_all(&encode(p)?).await?;
    conn.shutdown().await?;
    let mut raw = vec![];
    conn.take(2048).read_to_end(&mut raw).await?;
    let r: Report = decode(&raw, 2047)?;
    if &r.policy != p || r.node != c.role {
        return Err(bad());
    }
    Ok(r)
}
async fn sync(client: &reqwest::Client, mut r: Report, key: &Ed25519KeyPair) -> io::Result<Policy> {
    r.boot = post(client, "/links/v1/challenge", &serde_json::json!({}), 1024).await?;
    if r.boot.len() != 24 {
        return Err(bad());
    }
    let prior = r.policy.clone();
    let next: Policy = post(
        client,
        "/links/v1/report",
        &Packet::sign(r, REPORT, key)?,
        1024,
    )
    .await?;
    if !Topology::pilot().allows(&next)
        || next.revision < prior.revision
        || next.revision == prior.revision && next != prior
    {
        return Err(bad());
    }
    if next != prior {
        let path = Path::new("./order.json");
        if file::<Policy>(path, 2048, true)? != prior {
            return Err(bad());
        }
        atomic(path, &encode(&next)?)?
    }
    Ok(next)
}
pub async fn run(args: &[&str]) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    if let [action] = args
        && matches!(
            *action,
            "prepare" | "activate" | "verify" | "rollback" | "register"
        )
    {
        return mac_lifecycle::run(action).await;
    }
    #[cfg(target_os = "linux")]
    if let [role, action] = args
        && matches!(*role, "A" | "B" | "C")
        && matches!(
            *action,
            "prepare" | "public" | "activate" | "verify" | "rollback"
        )
    {
        return linux_lifecycle::run(role, action).await;
    }
    let t = Topology::pilot();
    match args {
        [cmd, ..] if cmd.starts_with("roster-") => return roster(args).await,
        ["member-keygen" | "member-public"] => return member(args[0] == "member-keygen"),
        ["init"] => {
            exclusive("report.seed", &random::<32>()?)?;
            return exclusive("order.json", &encode(&t.initial())?);
        }
        ["proof"] => return proof(),
        ["catalog"] => {
            let v: Catalog = input(8192)?;
            if !v.valid(&t) {
                return Err(bad());
            }
            println!("{}", v.binding()?);
            return Ok(());
        }
        ["public"] => {
            println!("{}", STANDARD.encode(seed("report.seed")?.public_key()));
            return Ok(());
        }
        _ => {}
    }
    let c = Endpoints::load()?;
    if matches!(args, ["witness"] | ["witness-preview", _]) {
        let inventory: Inventory = if args.len() == 2 {
            preview(args[1]).await?
        } else {
            input(7899)?
        };
        return output(&inventory.sign(&t, &c.role, &seed("report.seed")?, now())?);
    }
    let ["serve" | "inspect" | "local", bin] = args else {
        return Err(bad());
    };
    if !Path::new(bin).is_absolute() {
        return Err(bad());
    }
    let cli = Cli {
        bin,
        port: c.port(),
    };
    if args[0] == "local" {
        return local(&c, &cli).await;
    }
    let key = seed("report.seed")?;
    let mut p: Policy = file(Path::new("./order.json"), 2048, true)?;
    if !t.allows(&p) {
        return Err(bad());
    }
    let physical = physical::setup(&c, args[0] == "serve").await?;
    if args[0] == "inspect" {
        let r = observe::pilot(&c, &cli, p, false, physical.is_some()).await;
        print!("node={} revision={}", r.node, r.policy.revision);
        for id in &t.config.contacts {
            print!(" {id}={}", r.links[id])
        }
        for (id, via) in r.paths {
            print!(" {id}:{via}")
        }
        println!();
        return Ok(());
    }
    let mut online = false;
    loop {
        let start = now();
        let mut r = if c.role == "Mac" {
            observe::pilot(&c, &cli, p.clone(), true, physical.is_some()).await
        } else if let Ok(Ok(v)) = timeout(Duration::from_secs(18), remote_observe(&c, &p)).await {
            v
        } else {
            if online {
                println!("local observations unavailable")
            }
            online = false;
            sleep(Duration::from_secs(10)).await;
            continue;
        };
        r.at_ms = start;
        if r.node == t.config.admission_source {
            r.admission = commitment()
        }
        let result = match physical::http(physical).await {
            Ok(client) => sync(&client, r, &key).await,
            Err(e) => Err(e),
        };
        if online != result.is_ok() {
            online = result.is_ok();
            println!(
                "node={} reporting={} revision={}",
                c.role,
                online,
                result.as_ref().unwrap_or(&p).revision
            )
        }
        let delay = if let Ok(next) = result
            && next != p
        {
            p = next;
            2
        } else {
            20
        };
        sleep(Duration::from_secs(delay)).await;
    }
}
