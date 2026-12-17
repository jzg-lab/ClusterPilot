use super::*;
use serde_json::Value;
use std::process::Stdio;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
};
pub(super) struct Runner {
    dir: PathBuf,
    pub role: Role,
    cmd: Option<Child>,
    digest: String,
    stop_at: i64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Trust {
    public: String,
    network: String,
    contact: String,
}
impl Runner {
    pub fn new(dir: PathBuf, role: Role) -> Self {
        Self {
            dir,
            role,
            cmd: None,
            digest: String::new(),
            stop_at: 0,
        }
    }
    fn store(&self) -> PathBuf {
        self.dir.join("accepted")
    }
    fn rpc(&self) -> String {
        let slot = self
            .role
            .assignment
            .address
            .parse::<std::net::Ipv4Addr>()
            .expect("validated assignment")
            .octets()[3];
        format!("127.0.0.1:{}", 17462 + u16::from(slot) - 224)
    }
    fn pin(&self) -> bool {
        let path = self.store();
        let a = &self.role.assignment;
        path.symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.mode() & 0o077 == 0)
            && matches!(path.join("signer.pk8").symlink_metadata(),Err(e) if e.kind()==io::ErrorKind::NotFound)
            && file::<Trust>(&path.join("trust.json"), 8192, true)
                .is_ok_and(|t| t.contact == a.id && t.network == a.network && t.public == a.pin)
    }
    fn command(&self, name: &str) -> Command {
        let mut c = Command::new(self.dir.join(name));
        c.current_dir(&self.dir)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::null())
            .kill_on_drop(true);
        c
    }
    async fn output(&self, name: &str, args: &[&str], input: &[u8]) -> io::Result<Vec<u8>> {
        timeout(Duration::from_millis(1500), async {
            let mut child = self
                .command(name)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            child.stdin.take().ok_or_else(bad)?.write_all(input).await?;
            let mut data = vec![];
            child
                .stdout
                .take()
                .ok_or_else(bad)?
                .take(131073)
                .read_to_end(&mut data)
                .await?;
            if data.len() > 131072 || !child.wait().await?.success() {
                return Err(bad());
            }
            Ok(data)
        })
        .await
        .map_err(|_| bad())?
    }
    async fn verify(&self, action: &str, extra: &[&str], input: &[u8]) -> io::Result<Value> {
        let path = self.store();
        let mut args = vec![action, path.to_str().ok_or_else(bad)?];
        args.extend(extra);
        Ok(serde_json::from_slice(
            &self.output("clusterpilot-membership", &args, input).await?,
        )?)
    }
    pub async fn accept(&self, d: &Decision, raw: &[u8]) -> io::Result<()> {
        let a = &self.role.assignment;
        let signed = Publication::parse(raw)?;
        if !signed.valid(&a.pin, now() / 1000)
            || signed.policy.network != a.network
            || signed.policy.version != d.generation
            || hex(&sha(raw)) != d.hash
        {
            return Err(bad());
        }
        let next = self.dir.join("next.signed");
        atomic(&next, raw)?;
        let _cleanup = Cleanup(next);
        let v = if !self.store().try_exists()? {
            atomic(&self.dir.join("public.key"), a.pin.as_bytes())?;
            self.verify(
                "init",
                &[&a.network, &d.id, "public.key", "next.signed"],
                &[],
            )
            .await?
        } else {
            if !self.pin() {
                return Err(bad());
            }
            self.verify("apply", &["next.signed"], &[]).await?
        };
        if !self.pin()
            || v["version"] != d.generation
            || v["contact"] != d.id
            || v["active_members"].as_u64().unwrap_or(0) == 0
        {
            return Err(bad());
        }
        Ok(())
    }
    pub fn running(&self) -> bool {
        self.cmd.is_some()
    }
    pub fn alive(&mut self) -> bool {
        self.cmd
            .as_mut()
            .is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }
    pub async fn stop(&mut self) {
        if let Some(mut cmd) = self.cmd.take() {
            let _ = cmd.kill().await;
            let _ = cmd.wait().await;
        }
    }
    pub async fn guard(&self, d: &Decision) -> bool {
        self.pin()
            && self
                .verify("guard", &[&self.digest], &[])
                .await
                .is_ok_and(|v| {
                    v["stage"] == "guarded"
                        && v["version"] == d.generation
                        && v["stop_unix"] == self.stop_at
                        && v["active_members"].as_u64().unwrap_or(0) > 0
                        && now() / 1000 < self.stop_at
                })
    }
    pub async fn start(&mut self, d: &Decision) -> io::Result<()> {
        let a = &self.role.assignment;
        if d.action != "enabled" || d.id != a.id || !self.pin() || self.running() {
            return Err(bad());
        }
        let raw = read(
            &self.store().join(format!("{:020}.signed", d.generation)),
            6000,
            0o077,
        )?;
        let p = Publication::parse(&raw)?;
        if p.policy.network != a.network
            || !p.valid(&a.pin, now() / 1000)
            || hex(&sha(&raw)) != d.hash
        {
            return Err(bad());
        }
        let info = self.verify("render", &[], &[]).await?;
        if info["stage"] != "rendered"
            || info["contact"] != d.id
            || info["version"] != d.generation
            || info["network"] != a.network
            || info["active_members"].as_u64().unwrap_or(0) == 0
        {
            return Err(bad());
        }
        self.digest = info["digest"].as_str().ok_or_else(bad)?.into();
        self.stop_at = p
            .policy
            .members
            .iter()
            .map(|m| m.expiry_unix)
            .fold(p.policy.expires_unix, i64::min);
        if self.digest.is_empty() || !self.guard(d).await || self.stop_at * 1000 - now() < 1000 {
            return Err(bad());
        }
        drop(std::net::TcpListener::bind(self.rpc())?);
        let mut cmd = self.command("easytier-core");
        cmd.args([
            "--network-name",
            &a.network,
            "--instance-name",
            &format!("cp-admission-{}", a.id),
            "--bind-device",
            "false",
            "--hostname",
            &a.id,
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
            &format!("{}/24", a.address),
            "--rpc-portal",
            &self.rpc(),
            "--rpc-portal-whitelist",
            "127.0.0.1/32",
            "--console-log-level",
            "error",
            "--tcp-whitelist",
            "0",
            "--udp-whitelist",
            "0",
            "--credential-file",
            "accepted/members.json",
            "--peers",
            &format!("tcp://{}", a.relay),
        ])
        .env("HOME", &self.dir)
        .env("ET_NETWORK_SECRET", &a.authority)
        .env("ET_LOCAL_PRIVATE_KEY", &self.role.local);
        self.cmd = Some(cmd.spawn()?);
        Ok(())
    }
    async fn cli(&self, args: &[&str]) -> io::Result<Vec<u8>> {
        let rpc = self.rpc();
        let mut cmd = vec!["-p", &rpc, "-o", "json"];
        cmd.extend(args);
        self.output("easytier-cli", &cmd, &[]).await
    }
    pub async fn health(&mut self, d: &Decision) -> &'static str {
        if !self.alive() {
            return "fault";
        }
        let a = &self.role.assignment;
        let links = self
            .cli(&["connector", "list"])
            .await
            .ok()
            .and_then(|r| serde_json::from_slice::<Vec<Value>>(&r).ok());
        if !links.is_some_and(|v| {
            v.len() == 1
                && v[0]["url"]["url"] == format!("tcp://{}", a.relay)
                && v[0]["status"] == 0
        }) {
            return "disconnected";
        }
        let Some(peers) = self
            .cli(&["peer"])
            .await
            .ok()
            .and_then(|r| serde_json::from_slice::<Vec<Value>>(&r).ok())
        else {
            return "disconnected";
        };
        let mut local = 0;
        let mut relay = 0;
        for p in peers {
            if p["cost"] == "Local" {
                if p["ipv4"] != a.address || p["hostname"] != a.id {
                    return "fault";
                }
                local += 1
            }
            if p["cost"] == "p2p" {
                if p["hostname"] != "PublicServer_CP-D" || p["ipv4"] != "" {
                    return "disconnected";
                }
                relay += 1
            }
        }
        if local != 1 || relay != 1 {
            return "disconnected";
        }
        let Ok(raw) = self.cli(&["credential", "list"]).await else {
            return "fault";
        };
        if !self.verify("observe", &[], &raw).await.is_ok_and(|v| {
            v["stage"] == "runtime_metadata_match"
                && v["digest"] == self.digest
                && v["version"] == d.generation
                && v["active_members"].as_u64().unwrap_or(0) > 0
                && v["contact"] == d.id
        }) || !self.alive()
            || now() / 1000 >= self.stop_at
        {
            return "fault";
        }
        "running"
    }
}
