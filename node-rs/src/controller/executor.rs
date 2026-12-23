//! Independent, local-only installer. No caller-provided command, host,
//! file, key or environment. The target key is restricted to two operations.
use super::*;
use endpoint::{Membership, hostname, member};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    net::IpAddr,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    process::Stdio,
};
use tokio::{process::Command, sync::Mutex as AsyncMutex, time::timeout};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    public_ip: IpAddr,
    private_ip: IpAddr,
    private_name: String,
    user: String,
    port: u16,
    identity_file: PathBuf,
    known_hosts_file: PathBuf,
    bundle_file: PathBuf,
    membership_file: PathBuf,
    // Local operator opt-in, never supplied by an enrolling agent.
    inventory_profile: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    listen: SocketAddr,
    audit_file: PathBuf,
    agent: String,
    token_file: PathBuf,
    bootstrap_nodes: BTreeSet<String>,
    #[serde(default)]
    targets: BTreeMap<String, Target>,
}
struct Executor {
    cfg: Settings,
    token: String,
    audit: Mutex<Journal>,
    installing: AsyncMutex<()>,
}
type Attempt<T> = std::result::Result<T, (u16, &'static str)>;

impl Target {
    fn valid(&self) -> bool {
        (match self.private_ip {
            IpAddr::V4(a) => a.is_private(),
            IpAddr::V6(v) => v.is_unique_local(),
        }) && self.public_ip != self.private_ip
            && hostname(&self.private_name)
            && valid_id(&self.user)
            && self
                .inventory_profile
                .as_deref()
                .is_none_or(|p| valid_id(p) && p != "sample")
            && self.port != 0
            && [
                &self.identity_file,
                &self.known_hosts_file,
                &self.bundle_file,
                &self.membership_file,
            ]
            .iter()
            .all(|p| p.is_absolute())
    }
    async fn ssh(&self, host: IpAddr, input: Option<File>) -> Attempt<String> {
        let action = if input.is_some() {
            "clusterpilot-install"
        } else {
            "hostname"
        };
        let out = Command::new("/usr/bin/ssh")
            .env_clear()
            .env("LC_ALL", "C")
            .env("PATH", "/usr/bin:/bin")
            .args([
                "-F",
                "/dev/null",
                "-T",
                "-o",
                "BatchMode=yes",
                "-o",
                "StrictHostKeyChecking=yes",
                "-o",
                &format!("UserKnownHostsFile={}", self.known_hosts_file.display()),
                "-o",
                "GlobalKnownHostsFile=/dev/null",
                "-o",
                "HostKeyAlias=clusterpilot-target",
                "-o",
                "HostKeyAlgorithms=ssh-ed25519",
                "-o",
                "UpdateHostKeys=no",
                "-o",
                "IdentitiesOnly=yes",
                "-o",
                "IdentityAgent=none",
                "-o",
                "ClearAllForwardings=yes",
                "-o",
                "ConnectTimeout=5",
                "-i",
            ])
            .arg(&self.identity_file)
            .args([
                "-p",
                &self.port.to_string(),
                "-l",
                &self.user,
                "--",
                &host.to_string(),
                action,
            ])
            .stdin(input.map(Stdio::from).unwrap_or_else(Stdio::null))
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|_| (502, "ssh_failed"))?;
        if !out.status.success() {
            return Err((
                502,
                if String::from_utf8_lossy(&out.stderr).contains("Host key verification failed") {
                    "host_identity_error"
                } else {
                    "ssh_failed"
                },
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }
    async fn enroll(&self, node: &str, request: &str) -> Attempt<(&'static str, String)> {
        let digest =
            sha(&fs::read(&self.known_hosts_file).map_err(|_| (503, "target_unavailable"))?);
        match member(&self.membership_file, node) {
            Ok(m) if m.trust_digest == digest => return Ok(("already_joined", m.hostname)),
            Ok(_) => return Err((409, "host_identity_error")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err((503, "membership_unavailable")),
        }
        let name = self.ssh(self.public_ip, None).await?;
        if !hostname(&name) {
            return Err((502, "invalid_hostname"));
        }
        let file = File::open(&self.bundle_file).map_err(|_| (503, "bundle_unavailable"))?;
        self.ssh(self.public_ip, Some(file))
            .await
            .map_err(|_| (502, "install_failed"))?;
        timeout(Duration::from_secs(55), async {
            loop {
                let ips = tokio::net::lookup_host((self.private_name.as_str(), self.port))
                    .await
                    .map_err(|_| (502, "private_address_error"))?
                    .collect::<Vec<_>>();
                if ips.is_empty() || ips.iter().any(|a| a.ip() != self.private_ip) {
                    return Err((502, "private_address_error"));
                }
                match self.ssh(self.private_ip, None).await {
                    Ok(n) if n == name => return Ok(()),
                    Ok(_) | Err((_, "host_identity_error")) => {
                        return Err((502, "private_identity_error"));
                    }
                    _ => sleep(Duration::from_secs(2)).await,
                }
            }
        })
        .await
        .map_err(|_| (502, "private_verify_failed"))??;
        let m = Membership {
            node: node.into(),
            request_id: request.into(),
            hostname: name.clone(),
            trust_digest: digest,
        };
        save_member(&self.membership_file, &m).map_err(|_| (503, "membership_unavailable"))?;
        Ok(("joined", name))
    }
}
fn save_member(path: &Path, m: &Membership) -> Result<()> {
    let tmp = path.with_file_name(format!(".enrolling-{}", nonce()?));
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    let saved = (|| {
        writeln!(f, "{}", serde_json::to_string(m)?)?;
        f.set_permissions(fs::Permissions::from_mode(0o640))?;
        f.sync_all()?;
        fs::hard_link(&tmp, path)?;
        File::open(path.parent().unwrap())?.sync_all()
    })();
    let _ = fs::remove_file(tmp);
    saved
}
async fn handle(State(s): State<Arc<Executor>>, r: Request) -> Response {
    let path = r.uri().path().split('/').collect::<Vec<_>>();
    let ["", "v1", "nodes", node, "bootstrap"] = path.as_slice() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if r.method() != "POST" {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    if !valid_id(node)
        || r.uri().query().is_some()
        || r.headers().contains_key("transfer-encoding")
        || r.headers().get("content-length").is_some_and(|v| v != "0")
    {
        return failure(400, "invalid_request");
    }
    let Ok(id) = nonce() else {
        return failure(503, "request_id_unavailable");
    };
    let mut e =
        json!({"action":"bootstrap","request_id":id,"node":node,"result":"unauthenticated"});
    if !authorized(r.headers(), &s.token) {
        return audit_reply(&s.audit, e, 401);
    }
    e["agent"] = json!(s.cfg.agent);
    if !s.cfg.bootstrap_nodes.contains(*node) {
        e["result"] = json!("forbidden");
        return audit_reply(&s.audit, e, 403);
    }
    let Some(t) = s.cfg.targets.get(*node) else {
        e["result"] = json!("bootstrap_unavailable");
        return audit_reply(&s.audit, e, 501);
    };
    let Ok(_guard) = s.installing.try_lock() else {
        e["result"] = json!("bootstrap_busy");
        return audit_reply(&s.audit, e, 409);
    };
    let code = match timeout(Duration::from_secs(200), t.enroll(node, &id))
        .await
        .unwrap_or(Err((502, "install_unconfirmed")))
    {
        Ok((result, host)) => {
            e["result"] = json!(result);
            e["hostname"] = json!(host);
            200
        }
        Err((status, reason)) => {
            e["result"] = json!(reason);
            status
        }
    };
    let joined = e["result"] == "joined";
    let response = audit_reply(&s.audit, e, code);
    if joined
        && response.status() == StatusCode::OK
        && let Some(profile) = t.inventory_profile.as_deref()
    {
        // A missing or busy subscriber must never cause an installation retry.
        if notify_joined(
            Path::new("/run/clusterpilot-service-events/notify.sock"),
            node,
            profile,
            &id,
        )
        .is_err()
        {
            eprintln!("inventory notification unavailable after enrollment");
        }
    }
    response
}

fn notify_joined(path: &Path, node: &str, profile: &str, id: &str) -> std::io::Result<()> {
    let socket = std::os::unix::net::UnixDatagram::unbound()?;
    socket.set_nonblocking(true)?;
    socket.send_to(format!("{node} {profile} installed {id}").as_bytes(), path)?;
    Ok(())
}
pub(super) async fn run(path: &Path) -> Result<()> {
    let cfg: Settings = decode(path)?;
    if !valid_id(&cfg.agent)
        || cfg.bootstrap_nodes.iter().any(|s| !valid_id(s))
        || cfg
            .targets
            .iter()
            .any(|(id, t)| !valid_id(id) || !t.valid())
    {
        return Err(bad("invalid executor config"));
    }
    let socket = listen(cfg.listen).await?;
    let s = Executor {
        token: token(&cfg.token_file)?,
        audit: Mutex::new(Journal::open(&cfg.audit_file)?),
        installing: AsyncMutex::new(()),
        cfg,
    };
    axum::serve(
        socket,
        Router::new().fallback(handle).with_state(Arc::new(s)),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_signal_contains_only_local_scope_and_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("change.sock");
        let receiver = std::os::unix::net::UnixDatagram::bind(&path).unwrap();
        let id = nonce().unwrap();
        notify_joined(&path, "C", "trial", &id).unwrap();
        let mut data = [0; 192];
        let size = receiver.recv(&mut data).unwrap();
        assert_eq!(&data[..size], format!("C trial installed {id}").as_bytes());
    }
}
