use super::*;
use std::net::Ipv4Addr;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    core: PathBuf,
    verifier: PathBuf,
    network: String,
    ip: Ipv4Addr,
    rpc: u16,
    relay: Ipv4Addr,
    port: u16,
}
impl Config {
    fn valid(&self) -> io::Result<()> {
        for p in [&self.core, &self.verifier] {
            let meta = p.metadata()?;
            check(p.is_absolute() && meta.is_file() && meta.mode() & 0o022 == 0)?
        }
        check(
            crate::state_io::id(&self.network)
                && self.ip.is_private()
                && self.rpc >= 1024
                && self.port >= 1024
                && self.rpc != self.port
                && (self.relay.is_loopback()
                    || (!self.relay.is_private()
                        && !self.relay.is_link_local()
                        && !self.relay.is_unspecified()
                        && !self.relay.is_multicast()
                        && !self.relay.is_broadcast())),
        )
    }
    async fn call(&self, store: &Path, cmd: &str, args: &[&str]) -> io::Result<Value> {
        let mut v = vec![cmd, as_str(store)?];
        v.extend(args);
        Ok(serde_json::from_slice(
            &run(&self.verifier, &v, &[], 3).await?,
        )?)
    }
    async fn install(&self, store: &Path, contact: &str, feed: &Path) -> io::Result<()> {
        let signed = feed.join("current.signed");
        let pin = feed.join("public.key");
        if store.try_exists()? {
            private(store)?;
            check(store.join("signer.pk8").symlink_metadata().is_err())?;
            let key = String::from_utf8(read(&pin, 256)?).map_err(|_| invalid())?;
            check(
                small(&store.join("trust.json"))?
                    == json!({"network":self.network,"contact":contact,"public":key.trim()}),
            )?;
            self.call(store, "apply", &[as_str(&signed)?]).await?;
        } else {
            self.call(
                store,
                "init",
                &[&self.network, contact, as_str(&pin)?, as_str(&signed)?],
            )
            .await?;
        }
        Ok(())
    }
    async fn until(&self, store: &Path, v: &Value) -> io::Result<i64> {
        let state = self
            .call(store, "guard", &[v["digest"].as_str().ok_or_else(invalid)?])
            .await?;
        check(state["stage"] == "guarded" && state["version"] == v["version"])?;
        state["stop_unix"].as_i64().ok_or_else(invalid)
    }
    async fn supervise(
        &self,
        store: &Path,
        dir: &Path,
        contact: &str,
        secret: &str,
        identity: &str,
    ) -> io::Result<()> {
        private(store)?;
        check(
            matches!(store.join("signer.pk8").symlink_metadata(),Err(e) if e.kind()==io::ErrorKind::NotFound),
        )?;
        let info = self.call(store, "render", &[]).await?;
        check(
            info["contact"] == contact
                && info["network"] == self.network
                && info["active_members"].as_u64().unwrap_or(0) > 0,
        )?;
        let until = self.until(store, &info).await?;
        let remaining = until
            .checked_mul(1000)
            .and_then(|v| v.checked_sub(millis()))
            .ok_or_else(invalid)?;
        check(
            remaining > 1000
                && remaining <= 604800000
                && !secret.is_empty()
                && !identity.is_empty(),
        )?;
        let deadline = Instant::now() + Duration::from_millis(remaining as u64);
        let mut child = command(&self.core)
            .current_dir(dir)
            .env("HOME", dir)
            .env("ET_NETWORK_SECRET", secret)
            .env("ET_LOCAL_PRIVATE_KEY", identity)
            .args([
                "--network-name",
                &self.network,
                "--instance-name",
                &format!("cp-admission-{contact}"),
                "--bind-device",
                "false",
                "--hostname",
                contact,
                "--no-tun",
                "--secure-mode",
                "true",
                "--private-mode",
                "true",
                "--disable-upnp",
                "--disable-udp-hole-punching",
                "--disable-tcp-hole-punching",
                "--disable-ipv6",
                "--disable-p2p",
                "--stun-servers",
                "--stun-servers-v6",
                "--accept-dns",
                "false",
                "--disable-kcp-input",
                "--disable-quic-input",
                "--disable-relay-kcp",
                "--disable-relay-quic",
                "--no-listener",
                "--ipv4",
                &format!("{}/24", self.ip),
                "--rpc-portal",
                &format!("127.0.0.1:{}", self.rpc),
                "--rpc-portal-whitelist",
                "127.0.0.1/32",
                "--console-log-level",
                "error",
                "--tcp-whitelist",
                "0",
                "--udp-whitelist",
                "0",
                "--credential-file",
                as_str(&store.join("members.json"))?,
                "--peers",
                &format!("tcp://{}:{}", self.relay, self.port),
            ])
            .spawn()?;
        let marker = dir.join("state.json");
        let monitor = async {
            let mut signal =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
            loop {
                tokio::select! {
                _=signal.recv()=>return Ok(()),
                _=tokio::signal::ctrl_c()=>return Ok(()),
                _=child.wait()=>return Err(io::Error::other("publisher stopped")),
                _=sleep(Duration::from_millis(1250))=>{}
                }
                if now() >= until {
                    return Ok(());
                }
                check(self.until(store, &info).await? == until)?;
                let stamp = now();
                if stamp >= until {
                    return Ok(());
                }
                let state = json!({"version":info["version"],"pid":child.id(),"observed_unix":stamp,"stop_unix":until,"active_members":info["active_members"]});
                atomic(&marker, &serde_json::to_vec(&state)?, 0o600)?;
            }
        };
        let result = tokio::time::timeout_at(deadline, monitor)
            .await
            .unwrap_or(Ok(()));
        let _ = child.kill().await;
        let _ = child.wait().await;
        remove(&marker)?;
        result
    }
}
pub async fn guard(args: &[String]) -> io::Result<()> {
    restrict();
    let [cfg, store, runtime, opts @ ..] = args else {
        return Err(invalid());
    };
    let mut contact = "E";
    let mut provisioned = false;
    let mut seen = false;
    let mut iter = opts.iter();
    while let Some(k) = iter.next() {
        match k.as_str() {
            "--contact" if !seen => {
                contact = iter.next().ok_or_else(invalid)?;
                seen = true
            }
            "--provisioned" if !provisioned => provisioned = true,
            _ => return Err(invalid()),
        }
    }
    check(matches!(contact, "E" | "F"))?;
    let conf: Config = serde_json::from_slice(&read(Path::new(cfg), 8192)?)?;
    conf.valid()?;
    let dir = Path::new(runtime);
    private(dir)?;
    let store = Path::new(store);
    check(store.is_absolute() && dir.is_absolute())?;
    let _lock = lock(dir)?;
    remove(&dir.join("state.pending"))?;
    remove(&dir.join("state.json"))?;
    let mut secret = std::env::var("ET_NETWORK_SECRET").unwrap_or_default();
    let mut identity = std::env::var("ET_LOCAL_PRIVATE_KEY").unwrap_or_default();
    if provisioned {
        check(!root())?;
        let feed = PathBuf::from(env("CREDENTIALS_DIRECTORY")?);
        check(feed.is_absolute())?;
        if contact == "F" {
            let item = |k| -> io::Result<String> {
                Ok(String::from_utf8(read(&feed.join(k), 4096)?)
                    .map_err(|_| invalid())?
                    .trim()
                    .into())
            };
            secret = item("network")?;
            identity = item("identity")?;
            check(
                secret != identity
                    && (!conf.relay.is_loopback() || conf.network.starts_with("cp-lab-")),
            )?
        } else {
            check(env("ET_NETWORK_NAME")? == conf.network)?
        }
        conf.install(store, contact, &feed).await?;
    }
    conf.supervise(store, dir, contact, &secret, &identity)
        .await
}
