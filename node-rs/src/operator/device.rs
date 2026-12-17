use super::*;
use std::io::{IsTerminal, Read};
use std::net::{Ipv4Addr, SocketAddrV4};
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "PascalCase")]
pub struct Config {
    pub network: String,
    pub name: String,
    pub site: String,
    #[serde(rename = "IP")]
    pub ip: Ipv4Addr,
    pub root: String,
    pub generation: u64,
    #[serde(rename = "RPC")]
    pub rpc: u16,
    pub sync: u16,
    pub forward: u16,
    pub native: bool,
    pub loopback: bool,
    pub instance: String,
}
pub fn public(key: &[u8]) -> Result<String> {
    let raw: [u8; 32] = STANDARD
        .decode(key)
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| bad("invalid local key"))?;
    Ok(STANDARD.encode(x25519(raw, X25519_BASEPOINT_BYTES)))
}
pub fn private_ip(ip: Ipv4Addr) -> bool {
    ip.is_private() && !matches!(ip.octets()[3], 0 | 255)
}
fn subnet(a: Ipv4Addr, b: Ipv4Addr) -> bool {
    private_ip(b) && a.octets()[..3] == b.octets()[..3]
}
pub fn local(port: u16) -> String {
    format!("127.0.0.1:{port}")
}
pub fn free(endpoint: &str) -> Result<()> {
    std::net::TcpListener::bind(endpoint)
        .map(drop)
        .map_err(|_| bad("local port is already in use or unavailable"))
}
pub fn path(p: &Path) -> Result<&str> {
    p.to_str().ok_or_else(|| bad("expected UTF-8 path"))
}
impl Config {
    pub fn signed(&self) -> String {
        if self.loopback {
            local(self.sync)
        } else {
            format!("{}:{}", self.ip, self.sync)
        }
    }
    pub fn endpoint(&self) -> String {
        if self.native {
            self.signed()
        } else {
            local(self.sync)
        }
    }
    pub fn iface(&self) -> String {
        format!("cp{}", &sha(self.instance.as_bytes())[..10])
    }
    fn validate(&self) -> Result<()> {
        for n in [&self.network, &self.name, &self.site] {
            if n.len() > 64
                || !crate::state_io::id(n)
                || !n.as_bytes()[0].is_ascii_alphanumeric()
                || matches!(
                    n.to_ascii_lowercase().as_str(),
                    "direct" | "unknown" | "absent"
                )
            {
                return Err(bad("invalid or reserved device name"));
            }
        }
        if !private_ip(self.ip) || self.generation == 0 || self.generation >= (1 << 52) {
            return Err(bad("invalid private /24 host or generation"));
        }
        if self.native && (!cfg!(target_os = "linux") || self.loopback) {
            return Err(bad("native interface requires Linux"));
        }
        if self.sync == self.rpc
            || !(1024..=65280).contains(&self.forward)
            || [self.sync, self.rpc]
                .iter()
                .any(|n| *n < 1024 || (self.forward..=self.forward + 255).contains(n))
        {
            return Err(bad("overlapping or invalid ports"));
        }
        Ok(())
    }
    pub fn listener(&self, addr: &str) -> bool {
        addr.parse::<SocketAddrV4>().is_ok_and(|s| {
            let ip = *s.ip();
            ip.is_loopback() == self.loopback
                && !ip.is_multicast()
                && !ip.is_unspecified()
                && !ip.is_link_local()
                && !ip.is_broadcast()
                && ip != self.ip
                && s.port() >= 1024
        })
    }
    fn parse(args: &[&str], first: bool) -> Result<Self> {
        let (network, root) = if first {
            (args[0], "")
        } else {
            args[0]
                .split_once('@')
                .filter(|(_, k)| STANDARD.decode(k).is_ok_and(|b| b.len() == 32))
                .ok_or_else(|| bad("expected NETWORK@OWNER_PUBLIC"))?
        };
        let mut uuid = random::<16>()?;
        uuid[6] = uuid[6] & 15 | 64;
        uuid[8] = uuid[8] & 63 | 128;
        let h = hex(&uuid);
        let mut c = Self {
            network: network.into(),
            root: root.into(),
            name: args[1].into(),
            site: args[2].into(),
            ip: args[3].parse().map_err(|_| bad("invalid address"))?,
            generation: 1,
            sync: 17412,
            rpc: 17413,
            forward: 17500,
            native: false,
            loopback: false,
            instance: format!(
                "{}-{}-{}-{}-{}",
                &h[..8],
                &h[8..12],
                &h[12..16],
                &h[16..20],
                &h[20..]
            ),
        };
        for opt in &args[if first { 6 } else { 4 }..] {
            match *opt {
                "tun" => c.native = true,
                "loopback" => c.loopback = true,
                s if s.starts_with("port=") => {
                    c.sync = s[5..].parse().map_err(|_| bad("expected port=NUMBER"))?;
                    c.rpc = c.sync.saturating_add(1);
                    c.forward = c.sync.saturating_add(2);
                }
                s if !first && s.starts_with("generation=") => {
                    c.generation = s[11..].parse().unwrap_or(0)
                }
                _ => return Err(bad("unknown installation option")),
            }
        }
        c.validate()?;
        Ok(c)
    }
}
impl App {
    pub fn config(&self) -> Result<Config> {
        let c: Config = load(&self.root.join("device/config.json"))
            .map_err(|_| bad("create a network or request to join first"))?;
        c.validate()?;
        let f = self.net().join("forward-base.json");
        if if c.native {
            exists(&f)
        } else {
            load::<u16>(&f).ok() != Some(c.forward)
        } {
            return Err(bad("inconsistent forwarding profile"));
        }
        Ok(c)
    }
    pub fn initialize(&self, args: &[&str], first: bool) -> Result<Value> {
        let mut c = Config::parse(args, first)?;
        let device = self.root.join("device");
        if exists(&device) {
            return Err(bad("identity already exists, use status or reissue"));
        }
        let stage = tempfile::Builder::new()
            .prefix(".joining-")
            .tempdir_in(&self.root)?;
        let dir = stage.path();
        if first {
            let owner = Path::new(args[5]);
            if !c.listener(args[4])
                || !owner.is_absolute()
                || exists(owner)
                || parent(owner)
                    .canonicalize()?
                    .starts_with(self.root.canonicalize()?)
            {
                return Err(bad(
                    "supply listener and new absolute owner directory outside installation",
                ));
            }
            free(args[4])?;
            c.root = text(&self.engine(owner, "owner", &[&c.network])?["root"]).into();
        }
        let key = STANDARD.encode(random::<32>()?);
        write(&dir.join("mesh.key"), key.as_bytes(), 0o600)?;
        if first {
            write(
                &dir.join("publisher.key"),
                STANDARD.encode(random::<32>()?).as_bytes(),
                0o600,
            )?
        }
        let net = dir.join("network");
        self.engine(&net, "enroll", &[&c.network, &c.name, &c.root])?;
        if !c.native {
            save(&net.join("forward-base.json"), &c.forward)?
        }
        let t = now();
        let spec = json!({"incarnation":c.generation,"domain":c.site,"ipv4":c.ip,"sync":c.signed(),"credential":{"id":format!("node-{}-{}",c.name,c.generation),"pubkey":public(key.as_bytes())?,"created_at_unix":t,"expiry_unix":t+365*86400}});
        let file = dir.join("request-spec.json");
        save(&file, &spec)?;
        let result = if first {
            let owner = Path::new(args[5]);
            let me = self.engine(&net, "request", &[path(&file)?])?;
            let plan = json!({"network":c.network,"version":1,"previous":"","issued_unix":t,"expires_unix":t+7*86400,
                "managers":[c.name],"publishers":[c.name],"devices":[me],"contacts":[{"id":c.name,"domain":c.site,"relay_only":false,"endpoint":args[4]}]});
            let planpath = dir.join("genesis.json");
            save(&planpath, &plan)?;
            let review = self.engine(owner, "review", &[path(&planpath)?])?;
            let digest = text(&review["digest"]);
            self.engine(owner, "bootstrap", &[path(&planpath)?, digest])?;
            let history = self.engine(owner, "export", &[])?;
            let initial = dir.join("initial.json");
            save(&initial, &history)?;
            self.engine(&net, "install", &[path(&initial)?, digest])?;
            json!({"state":"created","network_pin":format!("{}@{}",c.network,c.root),"head":digest,"device":c.name})
        } else {
            self.issue(dir)?
        };
        save(&dir.join("config.json"), &c)?;
        fs::rename(dir, device)?;
        sync(&self.root)?;
        Ok(result)
    }
    pub fn issue(&self, dir: &Path) -> Result<Value> {
        let r = self.engine(
            &dir.join("network"),
            "pair-request",
            &[path(&dir.join("request-spec.json"))?],
        )?;
        save(&dir.join("application.json"), &r["envelope"])?;
        Ok(
            json!({"state":"pending_approval","request":self.root.join("device/application.json"),"fingerprint":r["fingerprint"],"window_seconds":600}),
        )
    }
    pub fn listener(&self, input: &str) -> Result<Value> {
        if self.running()? {
            return Err(bad("stop the local service before changing its listener"));
        }
        let cfg = self.config()?;
        let addr = if input == "off" {
            ""
        } else if cfg.listener(input) {
            free(input)?;
            input
        } else {
            return Err(bad("expected local IPv4 and non-privileged TCP port"));
        };
        save(&self.root.join("device/listener.json"), &addr)?;
        Ok(json!({"state":"configured","listening":false,"enabled_on_start":!addr.is_empty()}))
    }
    pub fn export(&self, file: &Path) -> Result<Value> {
        let before = self.call("status", &[])?;
        let history = self.call("export", &[])?;
        let after = self.call("status", &[])?;
        if before["head"] != after["head"] || after["enrolled"] != true {
            return Err(bad("state changed, retry export"));
        }
        publish(file, &serde_json::to_vec(&history)?)?;
        Ok(json!({"head":after["head"]["digest"],"history":file}))
    }
    pub fn admit(&self, args: &[&str]) -> Result<Value> {
        let out = Path::new(args[2]);
        if exists(out) {
            return Err(bad("choose a new history file or check status"));
        }
        let r = self.call("pair-admit", &args[..2])?;
        if r["outcome"] == "recovered_previous" {
            return Err(bad(
                "another decision recovered, check status and repeat approval",
            ));
        }
        let mut result = self
            .export(out)
            .map_err(|_| bad("decision stored, use export"))?;
        result["outcome"] = r["outcome"].clone();
        result["fingerprint"] = json!(args[1]);
        Ok(result)
    }
    pub fn change(&self, action: &str, args: &[&str]) -> Result<Value> {
        let mut draft = vec![action];
        let owner = matches!(action, "managers" | "publishers");
        draft.extend_from_slice(if owner { &args[1..] } else { args });
        let extra;
        if action == "renew" {
            extra = (now() + 604799).to_string();
            draft.push(&extra)
        } else if action == "move" {
            let mut c = self.config()?;
            let s = self.snapshot(&c)?;
            let ip = args[1].parse().map_err(|_| bad("invalid IP"))?;
            if !subnet(c.ip, ip) {
                return Err(bad("expected private address in current subnet"));
            }
            c.ip = ip;
            c.sync = s
                .plan
                .devices
                .iter()
                .find(|d| d.id == args[0])
                .ok_or_else(|| bad("unknown peer"))?
                .sync
                .port();
            extra = c.signed();
            draft.push(&extra)
        }
        let plan = self.call("draft", &draft)?;
        if action == "contacts"
            && plan["contacts"].as_array().is_none_or(|cs| {
                cs.is_empty()
                    || cs.iter().any(|c| {
                        !text(&c["endpoint"])
                            .parse::<SocketAddrV4>()
                            .is_ok_and(|a| a.port() >= 1024)
                    })
            })
        {
            return Err(bad("unsupported contact"));
        }
        let work = tempfile::tempdir_in(&self.root)?;
        let file = work.path().join("plan.json");
        save(&file, &plan)?;
        let review = self.call("review", &[path(&file)?])?;
        let digest = text(&review["digest"]);
        let mut approve = vec![path(&file)?, digest];
        let signature = work.path().join("designation.json");
        if review["owner_required"] == true {
            if !owner {
                return Err(bad("owner designation required"));
            }
            let dir = Path::new(args[0]);
            let hist = work.path().join("history.json");
            let h = self.export(&hist)?;
            self.engine(dir, "install", &[path(&hist)?, text(&h["head"])])?;
            let signed = self.engine(dir, "designate", &approve)?;
            save(&signature, &signed)?;
            approve.push(path(&signature)?)
        }
        self.call("approve", &approve)
    }
    pub fn adopt(&self, head: &str) -> Result<Value> {
        if self.running()? {
            return Err(bad("stop before adopting signed address"));
        }
        let mut c = self.config()?;
        let s: Snapshot = serde_json::from_value(self.call("snapshot", &[])?)?;
        let ip = s.me()?.ipv4;
        if s.status.head.digest != head || !subnet(c.ip, ip) {
            return Err(bad("unexpected digest or address"));
        }
        c.ip = ip;
        if self.snapshot(&c)?.status.head.digest != head {
            return Err(bad("assignment changed"));
        }
        save(&self.root.join("device/config.json"), &c)?;
        Ok(json!({"state":"approved_stopped","address":c.ip,"version":s.status.head.version}))
    }
    pub fn provision(&self, head: &str) -> Result<Value> {
        let c = self.config()?;
        let verify = || {
            let s = self.snapshot(&c)?;
            if !s.publisher() || s.status.head.digest != head {
                return Err(bad("expected verified publisher assignment"));
            }
            Ok(s.status.head.version)
        };
        verify()?;
        let input = std::io::stdin();
        if input.is_terminal() {
            return Err(bad("use a dedicated private input stream"));
        }
        let mut data = Vec::new();
        input.take(45).read_to_end(&mut data)?;
        if data.len() != 44
            || !STANDARD
                .decode(&data)
                .is_ok_and(|k| k.len() == 32 && k != [0; 32])
        {
            return Err(bad("invalid publisher provisioning input"));
        }
        let version = verify()?;
        publish(&self.root.join("device/publisher.key"), &data)?;
        Ok(
            json!({"state":"provisioned","device":c.name,"version":version,"runtime_verified":false}),
        )
    }
}
