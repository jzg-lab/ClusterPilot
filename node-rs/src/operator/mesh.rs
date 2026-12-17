//! A signed network projection is necessary but insufficient to open a
//! listener. Only local consent can do that. Runtime material stays private.
use super::*;
use device::{free, local, path};
use process::{child, stop};
use std::{
    net::{Ipv4Addr, SocketAddrV4, TcpStream},
    process::Child,
};
#[derive(Deserialize, Clone)]
pub struct Device {
    pub id: String,
    pub incarnation: u64,
    pub sync: SocketAddrV4,
    pub ipv4: Ipv4Addr,
    pub credential: Option<Credential>,
}
#[derive(Deserialize, Clone)]
pub struct Credential {
    pub pubkey: String,
    pub expiry_unix: i64,
}
#[derive(Deserialize, Clone)]
pub struct Contact {
    pub id: String,
    pub endpoint: SocketAddrV4,
}
#[derive(Deserialize, Clone)]
pub struct Plan {
    pub contacts: Vec<Contact>,
    pub network: String,
    pub devices: Vec<Device>,
    pub managers: Vec<String>,
    pub publishers: Vec<String>,
    pub expires_unix: i64,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct Head {
    pub version: u64,
    pub digest: String,
}
#[derive(Deserialize, Clone)]
pub struct Status {
    pub head: Head,
    pub device: String,
    pub enrolled: bool,
    pub publication_valid: bool,
}
#[derive(Deserialize, Clone)]
pub struct Ingress {
    pub ipv4: Ipv4Addr,
    pub sources: Vec<Source>,
}
#[derive(Deserialize, Clone)]
pub struct Source {
    pub ipv4: Ipv4Addr,
    pub expires_unix: i64,
}
#[derive(Deserialize, Clone)]
pub struct Snapshot {
    pub plan: Plan,
    pub status: Status,
    pub ingress: Ingress,
}
impl Snapshot {
    pub fn me(&self) -> Result<&Device> {
        self.plan
            .devices
            .iter()
            .find(|d| d.id == self.status.device)
            .ok_or_else(|| bad("device absent"))
    }
    pub fn publisher(&self) -> bool {
        self.plan.publishers.contains(&self.status.device)
    }
    pub fn manager(&self) -> bool {
        self.plan.managers.contains(&self.status.device)
    }
}
#[derive(Clone, PartialEq, Default)]
pub struct Profile {
    publisher: bool,
    grants: String,
    listen: String,
    peers: Vec<String>,
    forwards: Vec<String>,
}
impl Profile {
    fn compatible(&self, p: &Self) -> bool {
        self.publisher == p.publisher
            && self.grants == p.grants
            && self.listen == p.listen
            && self.peers == p.peers
    }
}
impl App {
    pub fn snapshot(&self, c: &Config) -> Result<Snapshot> {
        let s: Snapshot = serde_json::from_value(self.call("snapshot", &[])?)?;
        let me = s.me()?;
        if c.name != s.status.device
            || c.network != s.plan.network
            || !s.status.enrolled
            || !s.status.publication_valid
            || c.generation != me.incarnation
            || me.ipv4 != c.ip
            || s.ingress.ipv4 != c.ip
            || me.sync.to_string() != c.signed()
            || me
                .credential
                .as_ref()
                .is_none_or(|m| m.expiry_unix <= now())
            || s.plan.expires_unix <= now()
        {
            return Err(bad(
                "network expired, retired or inconsistent with this installation",
            ));
        }
        Ok(s)
    }
    fn profile(&self, c: &Config, s: &Snapshot) -> Result<Profile> {
        let approved = self.root.join("device/listener.json");
        let genesis = self.root.join("device/genesis.json");
        let mut p = Profile {
            publisher: s.publisher(),
            ..Default::default()
        };
        if exists(&approved) {
            p.listen = load(&approved)?;
            if !p.listen.is_empty() && !c.listener(&p.listen) {
                return Err(bad("invalid locally approved listener"));
            }
        } else if exists(&genesis) {
            let init: Plan = load(&genesis)?;
            let [only] = init.contacts.as_slice() else {
                return Err(bad("invalid initial contacts"));
            };
            if only.id != c.name || !c.listener(&only.endpoint.to_string()) {
                return Err(bad("invalid initial contact"));
            }
            if s.plan
                .contacts
                .iter()
                .any(|x| x.id == c.name && x.endpoint == only.endpoint)
            {
                p.listen = only.endpoint.to_string()
            }
        }
        if p.publisher {
            if self.call("check", &[]).is_err() {
                self.call("render", &[])?;
            }
            p.grants = sha(&read(&self.net().join("members.json"), 4 << 20)?);
        }
        for addr in &s.plan.contacts {
            if addr.endpoint.ip().is_loopback() != c.loopback
                || addr.endpoint.ip().is_link_local()
                || addr.endpoint.port() < 1024
            {
                return Err(bad("unsupported contact address"));
            }
            if addr.id != c.name {
                p.peers.push(format!("tcp://{}", addr.endpoint))
            }
        }
        if p.listen.is_empty() && p.peers.is_empty() {
            return Err(bad("no approved contacts"));
        }
        if !c.native {
            for d in &s.plan.devices {
                if d.id == c.name {
                    continue;
                }
                let port = c.forward + u16::from(d.ipv4.octets()[3]);
                p.forwards.push(format!(
                    "tcp://{}/{}:{}",
                    local(port),
                    d.ipv4,
                    d.sync.port()
                ))
            }
        }
        Ok(p)
    }
    fn mesh(&self, c: &Config, s: &Snapshot, p: &Profile, dir: &Path) -> Result<Command> {
        let key = read(&self.root.join("device/mesh.key"), 64)?;
        if device::public(&key)?
            != s.me()?
                .credential
                .as_ref()
                .ok_or_else(|| bad("missing credential"))?
                .pubkey
        {
            return Err(bad("wrong mesh identity"));
        }
        let k = std::str::from_utf8(&key).map_err(|_| bad("invalid mesh key"))?;
        let cfg = dir.join("node.toml");
        write(
            &cfg,
            format!("instance_id = {}\n", json!(c.instance)).as_bytes(),
            0o600,
        )?;
        let mut cmd = child(self, "easytier-core");
        cmd.current_dir(dir).arg("-c").arg(cfg).args([
            "--network-name",
            &c.network,
            "--hostname",
            &c.name,
            "--instance-name",
            &format!("cp-{}", c.name),
            "--secure-mode",
            "true",
            "--private-mode",
            "true",
            "--disable-upnp",
            "--disable-ipv6",
            "--disable-udp-hole-punching",
            "--disable-tcp-hole-punching",
            "--stun-servers",
            "--stun-servers-v6",
            "--accept-dns",
            "false",
            "--rpc-portal",
            &local(c.rpc),
            "--rpc-portal-whitelist",
            "127.0.0.1",
            "--ipv4",
            &format!("{}/24", c.ip),
        ]);
        if c.native {
            cmd.arg("--dev-name").arg(c.iface());
        } else {
            cmd.args([
                "--no-tun",
                "--tcp-whitelist",
                &c.sync.to_string(),
                "--udp-whitelist",
                "0",
            ]);
            if !p.forwards.is_empty() {
                cmd.arg("--port-forward").args(&p.forwards);
            }
        }
        if p.listen.is_empty() {
            cmd.arg("--no-listener");
        } else {
            let url = format!("tcp://{}", p.listen);
            cmd.args(["--listeners", &url, "--mapped-listeners", &url]);
        }
        if !p.peers.is_empty() {
            cmd.arg("--peers").args(&p.peers);
        }
        if p.publisher {
            let seed = read(&self.root.join("device/publisher.key"), 128)
                .map_err(|_| bad("publisher requires separate local provisioning"))?;
            if seed.len() != 44 || !STANDARD.decode(&seed).is_ok_and(|v| v.len() == 32) {
                return Err(bad("invalid local provisioning"));
            }
            let live = read(&self.net().join("members.json"), 4 << 20)?;
            if sha(&live) != p.grants {
                return Err(bad("membership changed during publication"));
            }
            let file = dir.join("live-members.json");
            write(&file, &live, 0o600)?;
            cmd.arg("--credential-file")
                .arg(file)
                .env("ET_NETWORK_SECRET", std::str::from_utf8(&seed).unwrap())
                .env("ET_LOCAL_PRIVATE_KEY", k);
        } else {
            cmd.env("ET_CREDENTIAL", k);
        }
        Ok(cmd)
    }
}
#[derive(Default)]
struct Discovery {
    next: Option<Instant>,
    attempts: u32,
    empty: u32,
    done: bool,
}
fn ready(s: &str) -> bool {
    s.parse()
        .is_ok_and(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok())
}
impl Discovery {
    fn stalled(&mut self, a: &App, s: &Snapshot, p: &Profile) -> bool {
        if self.done
            || self.attempts >= 2
            || p.publisher
            || !p.listen.is_empty()
            || p.peers.is_empty()
            || s.plan.devices.len() < 2
        {
            return false;
        }
        let t = Instant::now();
        if t < *self.next.get_or_insert(t + Duration::from_secs(6)) {
            return false;
        }
        self.next = Some(t + Duration::from_secs(5));
        let mut inspect = || {
            let Ok(v) = a.call("discovery", &[]) else {
                return false;
            };
            if v["head"] != json!(s.status.head)
                || !v["observed_unix"]
                    .as_i64()
                    .is_some_and(|at| (0..=5).contains(&(now() - at)))
            {
                return false;
            }
            let (Some(members), Some(contacts)) = (
                v["member_routes"].as_array(),
                v["contact_sessions"].as_array(),
            ) else {
                return false;
            };
            if !members.is_empty() {
                self.done = true;
                return false;
            }
            !contacts.is_empty()
                || p.peers
                    .iter()
                    .any(|peer| peer.strip_prefix("tcp://").is_some_and(ready))
        };
        if !inspect() {
            self.empty = 0;
            return false;
        }
        self.empty += 1;
        if self.empty < 3 {
            return false;
        }
        self.empty = 0;
        self.attempts += 1;
        self.next = Some(t + Duration::from_secs(self.attempts as u64 * 10));
        inspect()
            && a.audit(
                "retry_discovery",
                &json!({"attempt":self.attempts,"version":s.status.head.version}),
            )
            .is_ok()
    }
}
#[derive(Default)]
pub struct Session {
    mesh: Option<Child>,
    engine: Option<Child>,
    run: Option<tempfile::TempDir>,
    profile: Option<Profile>,
    applied: String,
    discovery: Discovery,
    pub filter: filter::Guard,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop()
    }
}
impl Session {
    pub fn stop(&mut self) {
        if let Some(mut p) = self.engine.take() {
            stop(&mut p)
        }
        if let Some(mut p) = self.mesh.take() {
            stop(&mut p)
        }
        self.run = None;
        self.profile = None;
        self.applied.clear()
    }
    fn live(&mut self) -> bool {
        [&mut self.mesh, &mut self.engine]
            .iter_mut()
            .all(|c| c.as_mut().is_some_and(|p| matches!(p.try_wait(), Ok(None))))
    }
    fn refresh(&mut self, a: &App, c: &Config, s: &Snapshot, p: &Profile) -> bool {
        if c.native
            || c.instance.is_empty()
            || p.publisher
            || self.applied.is_empty()
            || !self.live()
            || self.profile.as_ref().is_none_or(|old| !old.compatible(p))
        {
            return false;
        }
        let h = &s.status.head;
        let r = a
            .call("refresh-forwards", &[&c.instance, &self.applied, &h.digest])
            .unwrap_or_default();
        let ok = r["head"]["digest"] == h.digest && self.live();
        let mut fields = json!({"version":h.version,"confirmed":ok});
        if ok {
            fields["added"] = r["added"].clone();
            fields["removed"] = r["removed"].clone();
            self.profile = Some(p.clone());
        }
        let _ = a.audit("refresh_forwards", &fields);
        ok
    }
    pub fn apply(
        &mut self,
        a: &App,
        c: &Config,
        s: &Snapshot,
        mut starting: impl FnMut() -> Result<()>,
    ) -> Result<()> {
        self.filter.update(c, s)?;
        let p = a.profile(c, s)?;
        if !c.native && !self.applied.is_empty() && self.applied != s.status.head.digest {
            crate::network::retirement::finish_forward(&a.net());
        }
        if (self.profile.as_ref() == Some(&p) || self.refresh(a, c, s, &p))
            && self.live()
            && !self.discovery.stalled(a, s, &p)
        {
            self.applied.clone_from(&s.status.head.digest);
            return Ok(());
        }
        starting()?;
        self.stop();
        free(&local(c.rpc))?;
        if !c.native {
            free(&c.endpoint())?;
            for d in &s.plan.devices {
                if d.id != c.name {
                    free(&local(c.forward + u16::from(d.ipv4.octets()[3])))?
                }
            }
        }
        if !p.listen.is_empty() {
            free(&p.listen)?
        }
        let dir = tempfile::Builder::new()
            .prefix(".running-")
            .tempdir_in(a.root.join("device"))?;
        let mesh = a.mesh(c, s, &p, dir.path())?.spawn()?;
        self.mesh = Some(mesh);
        self.run = Some(dir);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if self.mesh.as_mut().unwrap().try_wait()?.is_some() {
                return Err(bad("mesh process exited during startup"));
            }
            if a.call(
                "observer",
                &[path(&a.bin.join("easytier-cli"))?, &c.rpc.to_string()],
            )
            .is_ok()
                && free(&c.endpoint()).is_ok()
            {
                break;
            }
            if Instant::now() >= deadline {
                return Err(bad("mesh or private listener not ready"));
            }
            sleep(Duration::from_millis(120))
        }
        self.engine = Some(
            child(a, "clusterpilot-network")
                .arg("serve")
                .arg(a.net())
                .arg(c.endpoint())
                .current_dir(self.run.as_ref().unwrap().path())
                .spawn()?,
        );
        while !ready(&c.endpoint()) {
            if !self.live() || Instant::now() > deadline {
                return Err(bad("signed endpoint failed to start"));
            }
            sleep(Duration::from_millis(70));
        }
        if p.publisher {
            a.call("check-publisher", &[])?;
        }
        self.applied.clone_from(&s.status.head.digest);
        self.profile = Some(p);
        Ok(())
    }
}
