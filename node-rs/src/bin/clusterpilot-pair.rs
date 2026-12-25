//! Run as the operator of a dedicated, already initialized manager.
//! The web gateway only sees this local socket, never the manager's files.
#![forbid(unsafe_code)]
#[path = "shared/state_io.rs"]
#[allow(dead_code)]
mod state_io;
use clusterpilot_node::{
    interface::Snapshot,
    support::{nonce, sha, unhex},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use state_io::{Result, bad, decode, write_json};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    net::Ipv4Addr,
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::UnixListener,
    },
    path::PathBuf,
    process::Command,
    time::Duration,
};
use subtle::ConstantTimeEq;

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}
fn require(ok: bool) -> Result<()> {
    if ok { Ok(()) } else { Err(bad("denied")) }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Request {
    Owner(Owner),
    Device { digest: String, action: Device },
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Owner {
    Status,
    Invite { name: String },
    Cancel { id: String },
    Approve { id: String, fingerprint: String },
    Verify { id: String },
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Device {
    Claim {
        reply_digest: String,
    },
    Submit {
        fingerprint: String,
        application: Value,
    },
    Download,
    Poll,
    Finish {
        head: String,
    },
}

#[derive(Serialize, Deserialize)]
struct Invite {
    id: String,
    name: String,
    address: Ipv4Addr,
    expires: i64,
    phase: String,
    digest: String,
    fingerprint: String,
    head: String,
}
impl Invite {
    fn view(&self) -> Value {
        json!({"id":self.id,"name":self.name,"address":self.address,"expires":self.expires,
            "phase":self.phase,"fingerprint":self.fingerprint})
    }
}
#[derive(Serialize, Deserialize)]
struct Registration {
    id: String,
    name: String,
    address: Ipv4Addr,
    identity: String,
    verified: Option<i64>,
}
#[derive(Serialize, Deserialize, Default)]
struct Registry {
    pending: Option<Invite>,
    devices: Vec<Registration>,
}
struct Manager {
    root: PathBuf,
    dir: PathBuf,
    pin: String,
    local: String,
}
impl Manager {
    fn cp(&self, args: &[&str]) -> Result<Value> {
        let reply = Command::new(self.root.join("cpilot")).args(args).output()?;
        if !reply.status.success() {
            return Err(io::Error::other("operator unavailable"));
        }
        Ok(serde_json::from_slice(&reply.stdout)?)
    }
    fn members(&self) -> Result<Snapshot> {
        let snap = Snapshot::load(&self.root.join("device/network"))?;
        require(
            snap.local == self.local
                && self.pin.starts_with(&format!("{}@", snap.network))
                && snap
                    .members
                    .get(&self.local)
                    .is_some_and(|m| m.manager && m.until > now()),
        )?;
        Ok(snap)
    }
    fn inspect(&self, invite: &Invite, file: &str, fp: &str) -> Result<()> {
        require(state_io::key(fp).is_ok())?;
        let v = self
            .cp(&["inspect", file, fp])
            .map_err(|_| bad("invalid application"))?;
        require(
            v["state"] == "review"
                && v["device"] == invite.id
                && v["address"] == invite.address.to_string()
                && v["generation"] == 1
                && v["site"] == "unassigned"
                && v["paired"] == false
                && v["sync"] == format!("{}:17412", invite.address)
                && v["fingerprint"] == fp
                && v["credential_expires_unix"]
                    .as_i64()
                    .is_some_and(|t| t > now() && t <= now() + 365 * 86400),
        )
    }
    fn verify(&self, state: &mut Registry, id: &str, head: Option<&str>) -> Result<Value> {
        let row = state
            .devices
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or_else(|| bad("unknown"))?;
        let proof = self.cp(&["verify", id])?;
        let snap = self.members()?;
        require(
            proof["state"] == "connected"
                && proof["from"] == self.local
                && proof["to"] == id
                && proof["both_credentials_observed"] == true
                && proof["head"]["digest"] == snap.digest
                && head.is_none_or(|h| h == snap.digest)
                && snap
                    .members
                    .get(id)
                    .is_some_and(|m| m.identity == row.identity && m.address == row.address),
        )?;
        row.verified = Some(now());
        if head.is_some()
            && let Some(p) = &mut state.pending
            && p.id == id
        {
            p.phase = "connected".into();
        }
        write_json(&self.dir.join("registry.json"), state)?;
        Ok(json!({"phase":"connected","id":id}))
    }
    fn handle(&self, request: Request) -> Result<Value> {
        let file = self.dir.join("registry.json");
        let mut state: Registry = if file.try_exists()? {
            decode(&file)?
        } else {
            Registry::default()
        };
        let t = now();
        if let Some(p) = &state.pending
            && p.expires <= t
            && (p.phase != "approving" || !self.members()?.members.contains_key(&p.id))
        {
            state.pending = None;
            write_json(&file, &state)?;
        }
        let application = self.dir.join("application.json");
        let path = application.to_str().ok_or_else(|| bad("path"))?;
        let history = self.dir.join("decision.json");
        let pending = || bad("not pending");
        let out = match request {
            Request::Owner(Owner::Status) => {
                let snap = self.members()?;
                let devices: Vec<_> = state.devices.iter()
                    .filter(|r| snap.members.get(&r.id)
                        .is_some_and(|m| m.identity == r.identity && m.address == r.address && m.until > t))
                    .map(|r|json!({"id":r.id,"name":r.name,"address":r.address,"verified":r.verified}))
                    .collect();
                return Ok(
                    json!({"network":snap.network,"devices":devices,"pending":state.pending.as_ref().map(Invite::view)}),
                );
            }
            Request::Owner(Owner::Invite { name }) => {
                let name = name.trim();
                require(
                    (1..=40).contains(&name.chars().count()) && !name.chars().any(char::is_control),
                )?;
                require(
                    state
                        .pending
                        .as_ref()
                        .is_none_or(|p| p.phase == "connected"),
                )?;
                let snap = self.members()?;
                let [a, b, c, _] = snap.members[&snap.local].address.octets();
                let address = (1..=254)
                    .map(|i| Ipv4Addr::new(a, b, c, i))
                    .find(|ip| snap.members.values().all(|m| m.address != *ip))
                    .ok_or_else(|| bad("full"))?;
                let code = nonce()?;
                let invite = Invite {
                    id: format!("node-{}", &nonce()?[..16]),
                    name: name.into(),
                    address,
                    expires: t + 600,
                    phase: "issued".into(),
                    digest: sha(code.as_bytes()),
                    fingerprint: String::new(),
                    head: String::new(),
                };
                let out = json!({"pending":invite.view(),"code":code});
                state.pending = Some(invite);
                out
            }
            Request::Owner(Owner::Cancel { id }) => {
                let p = state.pending.as_ref().ok_or_else(pending)?;
                require(p.id == id && matches!(p.phase.as_str(), "issued" | "claimed" | "review"))?;
                state.pending = None;
                json!({"cancelled":true})
            }
            Request::Owner(Owner::Verify { id }) => return self.verify(&mut state, &id, None),
            Request::Owner(Owner::Approve { id, fingerprint }) => {
                let p = state.pending.as_ref().ok_or_else(pending)?;
                require(
                    p.id == id
                        && p.fingerprint == fingerprint
                        && matches!(p.phase.as_str(), "review" | "approving"),
                )?;
                let temp = tempfile::tempdir_in(&self.dir)?;
                let out = temp.path().join("history");
                let destination = out.to_str().unwrap();
                let approved = if self.members()?.members.contains_key(&id) {
                    // A crash can leave a committed member without the outbound receipt.
                    // Only return the exact signed candidate the owner already accepted.
                    require(p.phase == "approving")?;
                    let exported = self.cp(&["export", destination])?;
                    let history: Vec<Value> = decode(&out)?;
                    let body: Value = decode(&application)?;
                    let last = history.last().ok_or_else(pending)?;
                    require(
                        last["approval"]["plan"]["devices"]
                            .as_array()
                            .is_some_and(|rows| rows.contains(&body["request"]["device"])),
                    )?;
                    exported
                } else {
                    self.inspect(p, path, &fingerprint)?;
                    require(p.expires > now())?;
                    state.pending.as_mut().unwrap().phase = "approving".into();
                    write_json(&file, &state)?;
                    let committed = self.cp(&["approve", path, &fingerprint, destination])?;
                    require(committed["fingerprint"] == fingerprint)?;
                    committed
                };
                let snap = self.members()?;
                let m = snap.members.get(&id).ok_or_else(pending)?;
                let p = state.pending.as_mut().unwrap();
                require(
                    approved["head"] == snap.digest
                        && m.address == p.address
                        && m.generation == 1
                        && !m.manager
                        && !m.publisher
                        && !m.contact,
                )?;
                fs::rename(out, &history)?;
                p.head = snap.digest;
                p.phase = "approved".into();
                p.expires = now() + 600;
                state.devices.push(Registration {
                    id,
                    name: p.name.clone(),
                    address: p.address,
                    identity: m.identity.clone(),
                    verified: None,
                });
                json!({"pending":p.view()})
            }
            Request::Device { digest, action } => {
                let p = state.pending.as_mut().ok_or_else(pending)?;
                require(p.expires > t && bool::from(p.digest.as_bytes().ct_eq(digest.as_bytes())))?;
                match action {
                    Device::Claim { reply_digest } => {
                        require(
                            p.phase == "issued"
                                && unhex::<32>(&reply_digest).is_ok()
                                && reply_digest != digest,
                        )?;
                        p.digest = reply_digest;
                        p.phase = "claimed".into();
                        json!({"pin":self.pin,"manager":self.local,"id":p.id,"address":p.address,"expires":p.expires})
                    }
                    Device::Submit {
                        fingerprint,
                        application: body,
                    } => {
                        require(p.phase == "claimed")?;
                        write_json(&application, &body)?;
                        self.inspect(p, path, &fingerprint)?;
                        p.fingerprint = fingerprint;
                        p.phase = "review".into();
                        json!({"phase":"review"})
                    }
                    Device::Download => {
                        require(p.phase == "claimed")?;
                        return Ok(json!({"download":true}));
                    }
                    Device::Poll => {
                        require(p.phase != "issued")?;
                        if p.phase == "approved" {
                            let chain: Value = decode(&history)?;
                            return Ok(json!({"phase":"approved","head":p.head,"history":chain}));
                        }
                        return Ok(json!({"phase":p.phase}));
                    }
                    Device::Finish { head } => {
                        require(matches!(p.phase.as_str(), "approved" | "connected"))?;
                        let id = p.id.clone();
                        return self.verify(&mut state, &id, Some(&head));
                    }
                }
            }
        };
        write_json(&file, &state)?;
        Ok(out)
    }
}

fn main() -> Result<()> {
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    let args: Vec<_> = std::env::args().skip(1).map(PathBuf::from).collect();
    let [root, dir, socket] = args.as_slice() else {
        return Err(bad("expected MANAGER PRIVATE_STATE SOCKET"));
    };
    require(args.iter().all(|p| p.is_absolute() && p.to_str().is_some()))?;
    let lock = File::open(dir)?;
    require(lock.metadata()?.permissions().mode() & 0o077 == 0)?;
    lock.try_lock().map_err(io::Error::from)?;
    let config: Value = decode(&root.join("device/config.json"))?;
    let field = |key: &str| {
        config[key]
            .as_str()
            .ok_or_else(|| bad("manager configuration"))
    };
    let manager = Manager {
        root: root.clone(),
        dir: dir.clone(),
        pin: format!("{}@{}", field("Network")?, field("Root")?),
        local: field("Name")?.into(),
    };
    manager.members()?;
    if let Ok(meta) = socket.symlink_metadata() {
        require(meta.file_type().is_socket())?;
        fs::remove_file(socket)?;
    }
    let server = UnixListener::bind(socket)?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o660))?;
    for stream in server.incoming() {
        let Ok(mut stream) = stream else { continue };
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        let request = serde_json::from_reader((&stream).take(32769));
        let reply = match request
            .map_err(io::Error::from)
            .and_then(|r| manager.handle(r))
        {
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => json!({"error":"denied"}),
            Err(_) => json!({"error":"unavailable"}),
        };
        let _ = stream.write_all(reply.to_string().as_bytes());
    }
    Ok(())
}
