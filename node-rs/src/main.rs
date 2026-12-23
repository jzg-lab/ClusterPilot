//! Fixed, read-only HTTPS endpoint. No arbitrary commands, controller RPC or remote execution.
#![forbid(unsafe_code)]
mod deadline;
#[cfg(feature = "lab-tasks")]
mod lab_tasks;
#[cfg(feature = "preview-jobs")]
mod previews;
mod projects;
mod resources;
mod roster;
mod windows;
use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use axum_server::tls_rustls::RustlsConfig;
use clusterpilot_node::access::{Action, Principal, Rule};
use clusterpilot_node::{DeviceClient, DeviceReads, DeviceStore, VerifiedRead};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    net::{SocketAddr, TcpListener},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use subtle::ConstantTimeEq;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    listen: SocketAddr,
    device_reads: Option<DeviceReads>,
    device_client: Option<DeviceClient>,
    audit_file: PathBuf,
    cert_file: PathBuf,
    key_file: PathBuf,
    #[serde(default)]
    token_file: Option<PathBuf>, // Original Go controller only
    #[serde(default)]
    node: String,
    #[serde(default)]
    version: u64,
    #[serde(default)]
    callers: Vec<Caller>,
    #[serde(default)]
    projects: BTreeMap<String, PathBuf>,
    #[cfg(feature = "lab-tasks")]
    lab_task_dir: Option<PathBuf>,
    #[cfg(feature = "preview-jobs")]
    preview: Option<previews::Config>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Caller {
    source: String,
    agent: String,
    token_file: PathBuf,
    #[serde(default)]
    read_hostname: bool,
    #[serde(default)]
    require_deadline: bool,
    read_window_key: Option<String>,
    #[serde(default)]
    read_resources: bool,
    service_inventory: Option<clusterpilot_node::service_inventory::Grant>,
    #[serde(default)]
    read_projects: std::collections::BTreeSet<String>,
    expires_unix: Option<i64>,
    #[cfg(feature = "lab-tasks")]
    #[serde(default)]
    lab_submit: bool,
    #[cfg(feature = "lab-tasks")]
    #[serde(default)]
    lab_read: bool,
    #[cfg(feature = "preview-jobs")]
    #[serde(default)]
    preview_submit: bool,
    #[cfg(feature = "preview-jobs")]
    #[serde(default)]
    preview_read: bool,
}

struct Identity {
    caller: Caller,
    token: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AppliedPolicy {
    // Older node versions reject this field rather than serving a protected
    // peer on the original TCP listener after a binary rollback.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    device_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    windows: Option<windows::Saved>,
    node: String,
    version: u64,
    digest: String,
}

impl AppliedPolicy {
    fn enforce(
        audit_path: &Path,
        node: &str,
        version: u64,
        identities: &[Identity],
        projects: &BTreeMap<String, PathBuf>,
        device: Option<&DeviceReads>,
        client: Option<&DeviceClient>,
    ) -> io::Result<Option<windows::Store>> {
        let mut name = audit_path.as_os_str().to_owned();
        name.push(".policy");
        let path = PathBuf::from(name);
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let old = match fs::read(&path) {
            Ok(raw) => Some(serde_json::from_slice::<Self>(&raw)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if version == 0 {
            if old.is_some() {
                return Err(invalid(
                    "a versioned policy was already applied to this node",
                ));
            }
            return Ok(None); // unchanged behavior for a fresh legacy-only service
        }
        let enabled = identities
            .iter()
            .any(|i| i.caller.read_window_key.is_some());
        let digest = Self::digest(identities, projects, device, client);
        let device_required = device.is_some() || old.as_ref().is_some_and(|p| p.device_required);
        if device_required
            && device.is_none()
            && identities.iter().any(|i| !windows::controller(&i.caller))
        {
            return Err(invalid("peer reads require the device listener"));
        }
        if let Some(old) = old {
            if node != old.node || version < old.version {
                return Err(invalid("policy node or version contradicts applied policy"));
            }
            if version == old.version {
                if digest != old.digest || device_required != old.device_required {
                    return Err(invalid("different grants reuse an applied policy version"));
                }
                File::open(parent)?.sync_all()?;
                if old.windows.is_some() != enabled {
                    return Err(invalid("read window state inconsistent with policy"));
                }
                return windows::Store::open(path, old, identities);
            }
        }
        let next = Self {
            device_required,
            windows: enabled.then(windows::Saved::default),
            node: node.into(),
            version,
            digest,
        };
        next.save(&path)?;
        windows::Store::open(path, next, identities)
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        // The caller holds the audit file lock for the lifetime of the service.
        // Write a separate file so a failed or torn write cannot reset the floor.
        let mut nonce = [0; 8];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| io::Error::other("cannot generate policy file name"))?;
        let mut pending = path.as_os_str().to_owned();
        pending.push(format!(".{:016x}.pending", u64::from_be_bytes(nonce)));
        let pending = PathBuf::from(pending);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&pending)?;
        let result = (|| -> io::Result<()> {
            serde_json::to_writer(&mut file, self)?;
            file.sync_all()?;
            fs::rename(&pending, path)?;
            File::open(parent)?.sync_all()
        })();
        if result.is_err() {
            let _ = fs::remove_file(pending);
        }
        result
    }

    fn digest(
        identities: &[Identity],
        projects: &BTreeMap<String, PathBuf>,
        device: Option<&DeviceReads>,
        client: Option<&DeviceClient>,
    ) -> String {
        let mut sorted: Vec<_> = identities.iter().collect();
        sorted.sort_unstable_by_key(|i| (&i.caller.source, &i.caller.agent));
        let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
        hash.update(b"clusterpilot-node authorization v1\0");
        for i in sorted {
            let c = &i.caller;
            for field in [c.source.as_bytes(), c.agent.as_bytes(), i.token.as_bytes()] {
                hash.update(&(field.len() as u64).to_be_bytes());
                hash.update(field);
            }
            hash.update(&[u8::from(c.read_hostname)]);
            match c.expires_unix {
                Some(t) => {
                    hash.update(&[1]);
                    hash.update(&t.to_be_bytes());
                }
                None => hash.update(&[0]),
            }
            #[cfg(feature = "lab-tasks")]
            let task_access = [c.lab_submit, c.lab_read];
            #[cfg(not(feature = "lab-tasks"))]
            let task_access = [false; 2];
            hash.update(&task_access.map(u8::from));
            // Preserve pre-upgrade digests when no new action is authorized.
            if c.require_deadline {
                hash.update(b"\xffrequire-deadline\0");
            }
            if let Some(key) = &c.read_window_key {
                hash.update(b"\xffread-window-key\0");
                hash.update(key.as_bytes());
            }
            if let Some(grant) = &c.service_inventory {
                hash.update(b"\xffservices\0");
                hash.update(&serde_json::to_vec(grant).expect("service grant"));
            }
            if c.read_resources {
                hash.update(b"\xffresources\0");
            }
            if !c.read_projects.is_empty() {
                hash.update(b"\xffread-projects\0");
                hash.update(&serde_json::to_vec(&c.read_projects).expect("validated project IDs"));
            }
            #[cfg(feature = "preview-jobs")]
            if c.preview_submit || c.preview_read {
                hash.update(b"\xffclusterpilot-ui-preview\0");
                hash.update(&[u8::from(c.preview_submit), u8::from(c.preview_read)]);
            }
        }
        if !projects.is_empty() {
            hash.update(b"\xffproject-paths\0");
            hash.update(&serde_json::to_vec(projects).expect("validated UTF8 checkout paths"));
        }
        if let Some(profile) = device {
            hash.update(b"\xffdevice-reads-v1\0");
            hash.update(&serde_json::to_vec(profile).expect("validated device profile"));
        }
        if let Some(profile) = client {
            hash.update(b"\xffdevice-client-v1\0");
            hash.update(&serde_json::to_vec(profile).expect("validated device client"));
        }
        hash.finish()
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

struct Service {
    node: String,
    version: u64,
    identities: Vec<Identity>,
    device_reads: bool,
    roster: Option<DeviceStore>,
    projects: BTreeMap<String, PathBuf>,
    audit: Mutex<File>,
    windows: Option<windows::Store>,
    #[cfg(feature = "lab-tasks")]
    lab: Option<Arc<lab_tasks::Lab>>,
    #[cfg(feature = "preview-jobs")]
    previews: Option<Arc<previews::Jobs>>,
}
fn valid_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn valid_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}

fn open_audit(path: &PathBuf) -> io::Result<File> {
    let mut f = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    f.try_lock().map_err(io::Error::from)?;
    // A torn last line is uncommitted. Never discard any newline-terminated row.
    let mut end = f.metadata()?.len();
    let mut buf = [0; 4096];
    while end > 0 {
        let n = end.min(buf.len() as u64) as usize;
        end -= n as u64;
        f.seek(SeekFrom::Start(end))?;
        f.read_exact(&mut buf[..n])?;
        if let Some(pos) = buf[..n].iter().rposition(|b| *b == b'\n') {
            end += pos as u64 + 1;
            break;
        }
    }
    if end != f.metadata()?.len() {
        f.set_len(end)?;
        f.sync_all()?;
    }
    Ok(f)
}

impl Service {
    fn load(mut c: Config) -> io::Result<Self> {
        if (!c.callers.is_empty() || c.version != 0) && (!valid_id(&c.node) || c.version == 0) {
            return Err(invalid(
                "peer grants require node and positive policy version",
            ));
        }
        if let Some(path) = c.token_file.take() {
            c.callers.push(Caller {
                source: "A".into(),
                agent: "controller".into(),
                token_file: path,
                read_hostname: true,
                require_deadline: false,
                read_window_key: None,
                read_resources: false,
                service_inventory: None,
                read_projects: Default::default(),
                expires_unix: None,
                #[cfg(feature = "lab-tasks")]
                lab_submit: false,
                #[cfg(feature = "lab-tasks")]
                lab_read: false,
                #[cfg(feature = "preview-jobs")]
                preview_submit: false,
                #[cfg(feature = "preview-jobs")]
                preview_read: false,
            });
        }
        if c.callers.is_empty() {
            return Err(invalid("no identities configured"));
        }
        if !c.projects.is_empty()
            && (c.version == 0
                || c.projects.iter().any(|(id, path)| {
                    !valid_id(id) || !projects::absolute(path) || path.to_str().is_none()
                }))
        {
            return Err(invalid(
                "projects require versioned policy, valid IDs and absolute roots",
            ));
        }
        let mut subjects = HashSet::new();
        let mut identities: Vec<Identity> = Vec::new();
        for caller in c.callers {
            if let Some(g) = &caller.service_inventory
                && (!windows::controller(&caller)
                    || caller.read_window_key.is_some()
                    || c.version == 0
                    || !caller.require_deadline
                    || !g.valid(OffsetDateTime::now_utc().unix_timestamp()))
            {
                return Err(invalid("invalid service inventory grant"));
            }
            if !valid_id(&caller.source)
                || !valid_id(&caller.agent)
                || !subjects.insert((caller.source.clone(), caller.agent.clone()))
            {
                return Err(invalid("invalid or duplicate principal"));
            }
            if caller
                .read_projects
                .iter()
                .any(|id| !c.projects.contains_key(id))
            {
                return Err(invalid("unknown project grant"));
            }
            let token = fs::read_to_string(&caller.token_file)?.trim().to_owned();
            if !valid_hex(&token, 64) || identities.iter().any(|i| i.token == token) {
                return Err(invalid("invalid or duplicate service credential"));
            }
            identities.push(Identity { caller, token });
        }
        #[cfg(feature = "lab-tasks")]
        let lab = match c.lab_task_dir {
            Some(path) if c.listen.ip().is_loopback() => {
                Some(Arc::new(lab_tasks::Lab::open(path)?))
            }
            Some(_) => return Err(invalid("lab tasks require a loopback listener")),
            None => None,
        };
        #[cfg(feature = "preview-jobs")]
        let previews = match c.preview {
            Some(p) if c.listen.ip().is_loopback() && c.version > 0 => {
                Some(Arc::new(previews::Jobs::open(p, &c.node)?))
            }
            Some(_) => {
                return Err(invalid(
                    "preview jobs require loopback and versioned policy",
                ));
            }
            None => None,
        };
        windows::validate(&identities)?;
        if let Some(client) = &c.device_client {
            if c.device_reads.is_some()
                || c.version == 0
                || identities.len() != 1
                || !windows::controller(&identities[0].caller)
            {
                return Err(invalid("device client requires a controller-only target"));
            }
            client.validate(&c.node, c.listen)?;
        }
        if let Some(device) = &c.device_reads {
            device.validate(&c.node, c.listen)?;
            let mut peers = identities
                .iter()
                .filter(|i| !windows::controller(&i.caller))
                .peekable();
            if peers.peek().is_none()
                || peers
                    .any(|i| i.caller.source != device.source || i.caller.read_window_key.is_none())
            {
                return Err(invalid(
                    "expected only the protected peer and management controller",
                ));
            }
        }
        let audit = open_audit(&c.audit_file)?;
        let windows = AppliedPolicy::enforce(
            &c.audit_file,
            &c.node,
            c.version,
            &identities,
            &c.projects,
            c.device_reads.as_ref(),
            c.device_client.as_ref(),
        )?;
        Ok(Service {
            node: c.node,
            version: c.version,
            identities,
            device_reads: c.device_reads.is_some(),
            roster: c
                .device_reads
                .as_ref()
                .map(DeviceReads::store)
                .or_else(|| c.device_client.as_ref().map(DeviceClient::store)),
            projects: c.projects,
            audit: Mutex::new(audit),
            windows,
            #[cfg(feature = "lab-tasks")]
            lab,
            #[cfg(feature = "preview-jobs")]
            previews,
        })
    }

    #[cfg(any(feature = "preview-jobs", feature = "lab-tasks"))]
    fn allows_job(&self, c: &Caller, submit: bool, grant: bool, now: i64) -> bool {
        let who = Principal {
            source: &c.source,
            agent: &c.agent,
        };
        Rule {
            principal: who,
            node: &self.node,
            version: self.version,
            expires: c.expires_unix,
        }
        .admits(
            who,
            &self.node,
            if submit {
                Action::Preview
            } else {
                Action::Review
            },
            now,
            self.version,
            |_| grant,
        )
    }
    fn identify(&self, headers: &HeaderMap) -> Option<&Caller> {
        let raw = single(headers, "authorization")?.strip_prefix("Bearer ")?;
        if !valid_hex(raw, 64) {
            return None;
        }
        self.identities
            .iter()
            .find(|i| bool::from(i.token.as_bytes().ct_eq(raw.as_bytes())))
            .map(|i| &i.caller)
    }

    fn record(&self, entry: Value) -> io::Result<()> {
        let mut line = serde_json::to_vec(&entry)?;
        line.push(b'\n');
        let mut f = self
            .audit
            .lock()
            .map_err(|_| io::Error::other("audit unavailable"))?;
        let start = f.metadata()?.len();
        if let Err(e) = f.write_all(&line).and_then(|()| f.sync_data()) {
            f.set_len(start)?;
            return Err(e);
        }
        Ok(())
    }

    fn authorize_entry(
        &self,
        caller: &Caller,
        proof: Option<&VerifiedRead>,
        entry: &mut Value,
    ) -> Result<(), deadline::Failure> {
        if !self.device_reads || windows::controller(caller) {
            if proof.is_none() {
                return Ok(());
            }
        } else if let Some(proof) = proof
            && caller.read_window_key.is_some()
            && let Ok(version) = proof.confirm(&caller.source, &self.node)
        {
            entry["device_version"] = json!(version);
            return Ok(());
        }
        entry["device_entry_denied"] = json!(true);
        Err((StatusCode::FORBIDDEN, "forbidden"))
    }

    fn query(
        &self,
        headers: &HeaderMap,
        action: &'static str,
        project: Option<&str>,
        proof: Option<&VerifiedRead>,
    ) -> (StatusCode, Value) {
        let caller = self.identify(headers);
        let id = single(headers, "x-request-id")
            .filter(|v| valid_hex(v, 32))
            .unwrap_or_default();
        let now = OffsetDateTime::now_utc();
        let mut entry = json!({"at":now.format(&Rfc3339).expect("UTC timestamp"),"node":self.node,
            "request_id":id,"action":action,"version":self.version});
        if let Some(c) = caller {
            entry["source"] = json!(c.source);
            entry["agent"] = json!(c.agent);
            if let Some(name) = project.filter(|name| valid_id(name)) {
                entry["project"] = json!(name);
            }
        }
        let mut body = json!({"request_id":id});
        let authorized = match caller {
            None => Err((StatusCode::UNAUTHORIZED, "unauthenticated")),
            Some(_) if id.is_empty() => Err((StatusCode::BAD_REQUEST, "invalid_request_id")),
            Some(c)
                if !Action::read(action, project).is_some_and(|act| {
                    let principal = Principal {
                        source: &c.source,
                        agent: &c.agent,
                    };
                    Rule {
                        principal,
                        node: &self.node,
                        version: self.version,
                        expires: c.expires_unix,
                    }
                    .admits(
                        principal,
                        &self.node,
                        act,
                        now.unix_timestamp(),
                        self.version,
                        |act| match act {
                            Action::Hostname => c.read_hostname,
                            Action::Services => c
                                .service_inventory
                                .as_ref()
                                .is_some_and(|g| now.unix_timestamp() < g.until),
                            Action::Capacity => c.read_resources,
                            Action::Revision(p) => c.read_projects.contains(p),
                            _ => false,
                        },
                    )
                }) =>
            {
                Err((StatusCode::FORBIDDEN, "forbidden"))
            }
            Some(c) => self
                .authorize_entry(c, proof, &mut entry)
                .and_then(|()| self.authorize_read(c, headers, &mut entry)),
        };
        let (status, result) = match authorized {
            Err(error) => error,
            Ok(()) if action == "project_revision" => {
                let name = project.expect("authorized project");
                match projects::sample(&self.projects[name]) {
                    Ok(revision) => {
                        let stamp = OffsetDateTime::now_utc()
                            .format(&Rfc3339)
                            .expect("UTC timestamp");
                        body = json!({"request_id":id,"sampled_at":stamp,"project":name,
                            "node":self.node,"revision":revision});
                        entry["sampled_at"] = json!(stamp);
                        entry["revision"] = json!(revision);
                        (StatusCode::OK, "ok")
                    }
                    Err(reason) => (StatusCode::SERVICE_UNAVAILABLE, reason),
                }
            }
            Ok(()) if action == "services" => {
                let caller = caller.unwrap();
                let grant = caller.service_inventory.as_ref().unwrap();
                let deadline = entry["deadline_ms"]
                    .as_i64()
                    .unwrap_or_default()
                    .min(caller.expires_unix.unwrap_or(i64::MAX).saturating_mul(1000));
                let report = grant.read(deadline);
                let end = OffsetDateTime::now_utc();
                if end.unix_timestamp() >= grant.until
                    || caller
                        .expires_unix
                        .is_some_and(|t| end.unix_timestamp() >= t)
                {
                    (StatusCode::FORBIDDEN, "forbidden")
                } else if clusterpilot_node::support::millis() >= deadline {
                    (StatusCode::REQUEST_TIMEOUT, "request_expired")
                } else if let Some(report) = report {
                    entry["sampled_at"] = json!(end.format(&Rfc3339).unwrap());
                    entry["observed"] = json!(report.observed);
                    body["sampled_at"] = entry["sampled_at"].clone();
                    body["node"] = json!(self.node);
                    body["services"] = json!(report);
                    (StatusCode::OK, "ok")
                } else {
                    (StatusCode::SERVICE_UNAVAILABLE, "inventory_unavailable")
                }
            }
            Ok(()) if action == "resources" => match resources::sample() {
                Ok(capacity) => {
                    let sampled = OffsetDateTime::now_utc()
                        .format(&Rfc3339)
                        .expect("UTC timestamp");
                    entry["sampled_at"] = json!(sampled);
                    entry["resources"] = json!(capacity);
                    body["sampled_at"] = json!(sampled);
                    body["resources"] = json!(capacity);
                    (StatusCode::OK, "ok")
                }
                Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "node_error"),
            },
            Ok(()) => match hostname::get()
                .ok()
                .and_then(|v| v.into_string().ok())
                .filter(|v| !v.is_empty())
            {
                Some(host) => {
                    let sampled = OffsetDateTime::now_utc()
                        .format(&Rfc3339)
                        .expect("UTC timestamp");
                    entry["hostname"] = json!(host);
                    entry["sampled_at"] = json!(sampled);
                    body["hostname"] = json!(host);
                    body["sampled_at"] = json!(sampled);
                    (StatusCode::OK, "ok")
                }
                None => (StatusCode::INTERNAL_SERVER_ERROR, "node_error"),
            },
        };
        entry["result"] = json!(result);
        if self.record(entry).is_err() {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"request_id":id,"error":"audit_unavailable"}),
            );
        }
        if !status.is_success() {
            body["error"] = json!(result)
        }
        (status, body)
    }
}

fn single<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = h.get_all(name).iter();
    let first = values.next()?;
    if values.next().is_some() {
        return None;
    }
    first.to_str().ok()
}

async fn read_hostname(
    State(service): State<Arc<Service>>,
    proof: Option<Extension<VerifiedRead>>,
    headers: HeaderMap,
) -> Response {
    read_action(service, headers, "hostname", None, proof).await
}
async fn read_services(
    State(service): State<Arc<Service>>,
    proof: Option<Extension<VerifiedRead>>,
    headers: HeaderMap,
) -> Response {
    read_action(service, headers, "services", None, proof).await
}
async fn read_resources(
    State(service): State<Arc<Service>>,
    proof: Option<Extension<VerifiedRead>>,
    headers: HeaderMap,
) -> Response {
    read_action(service, headers, "resources", None, proof).await
}
async fn read_project(
    State(service): State<Arc<Service>>,
    axum::extract::Path(project): axum::extract::Path<String>,
    headers: HeaderMap,
) -> Response {
    read_action(service, headers, "project_revision", Some(project), None).await
}
async fn read_action(
    service: Arc<Service>,
    headers: HeaderMap,
    action: &'static str,
    project: Option<String>,
    proof: Option<Extension<VerifiedRead>>,
) -> Response {
    let (status, body) = tokio::task::spawn_blocking(move || {
        service.query(&headers, action, project.as_deref(), proof.as_deref())
    })
    .await
    .unwrap_or_else(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"error":"node_error"}),
        )
    });
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

// The mesh service can start before the kernel has assigned its private
// address. Keep trying the same socket only. An occupied port, permission
// error or malformed configuration still fails immediately.
async fn bind_when_ready<T>(
    mut bind: impl FnMut() -> io::Result<T>,
    wait: std::time::Duration,
) -> io::Result<T> {
    let until = tokio::time::Instant::now() + wait;
    let mut pause = std::time::Duration::from_millis(100);
    loop {
        match bind() {
            Err(e) if e.kind() == io::ErrorKind::AddrNotAvailable => {
                let remaining = until.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero() {
                    return Err(e);
                }
                tokio::time::sleep(pause.min(remaining)).await;
                pause = (pause * 2).min(std::time::Duration::from_secs(1));
            }
            result => return result,
        }
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let path = match args.as_slice() {
        [path] => path,
        [role, path] if role == "node" => path,
        #[cfg(feature = "preview-jobs")]
        [cmd, directory, spool] if cmd == "preview-transfer-init" => {
            return Ok(previews::initialize(
                Path::new(directory),
                Path::new(spool),
            )?);
        }
        #[cfg(feature = "preview-jobs")]
        [cmd, directory] if cmd == "preview-transfer" => {
            return Ok(previews::control(Path::new(directory))?);
        }
        #[cfg(feature = "preview-jobs")]
        [cmd, source, backup] if cmd == "preview-report" => {
            return Ok(previews::inspect(
                Path::new(source),
                Path::new(backup),
                None,
            )?);
        }
        #[cfg(feature = "preview-jobs")]
        [cmd, source, backup, version] if cmd == "preview-verify" => {
            let version = version
                .to_str()
                .ok_or_else(|| invalid("bad preview version"))?;
            return Ok(previews::inspect(
                Path::new(source),
                Path::new(backup),
                Some(version),
            )?);
        }
        _ => return Err("usage: clusterpilot-node [node] CONFIG.json".into()),
    };
    let config: Config = serde_json::from_slice(&fs::read(path)?)?;
    let addr = config.listen;
    if addr.ip().is_unspecified() || addr.port() == 0 {
        return Err(invalid("explicit address and port required").into());
    }
    // ServerConfig selects the sole provider enabled in Cargo.toml.
    let tls = RustlsConfig::from_pem_file(&config.cert_file, &config.key_file).await?;
    let listener = bind_when_ready(
        || TcpListener::bind(addr),
        std::time::Duration::from_secs(15),
    )
    .await?;
    listener.set_nonblocking(true)?;
    let device = config.device_reads.clone();
    let device_client = config.device_client.clone();
    let service = Arc::new(Service::load(config)?);
    #[cfg(feature = "preview-jobs")]
    previews::serve_local(&service)?;
    let reads = Router::new()
        .route(
            "/v1/hostname",
            get(read_hostname).head(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .route(
            "/v1/resources",
            get(read_resources).head(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        );
    let app = reads
        .clone()
        .route(
            "/v1/services",
            get(read_services).head(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .route(
            "/v1/projects/{project}/revision",
            get(read_project).head(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        );
    let app = if service.windows.is_some() {
        app.route("/v1/read-windows", axum::routing::post(windows::receive))
            .layer(axum::extract::DefaultBodyLimit::max(4096))
    } else {
        app
    };
    #[cfg(feature = "lab-tasks")]
    let app = if service.lab.is_some() {
        app.route(
            "/v1/lab/tasks/{id}",
            get(lab_tasks::read).post(lab_tasks::submit),
        )
    } else {
        app
    };
    #[cfg(feature = "preview-jobs")]
    let app = if service.previews.is_some() {
        app.route(
            "/v1/preview/{id}",
            get(previews::read)
                .post(previews::submit)
                .head(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .route(
            "/v1/preview/{id}/artifact",
            get(previews::download).head(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
    } else {
        app
    };
    let app = if service.roster.is_some() {
        app.route(
            "/v1/device-roster",
            axum::routing::post(roster::receive)
                .layer(axum::extract::DefaultBodyLimit::max(64 * 1024)),
        )
    } else {
        app
    };
    let app = app.with_state(service.clone());
    if let Some(client) = device_client {
        tokio::spawn(client.serve(service.node.clone()));
    }
    if let Some(device) = device {
        let node = service.node.clone();
        let protected = reads.with_state(service);
        if device.shared {
            device
                .serve_shared(node, tls, listener, app, protected)
                .await?;
            return Ok(());
        }
        tokio::spawn(device.serve(node, tls.clone(), protected));
    }
    // Short, separately authenticated reads must not wait for a delayed ACK
    // between TLS handshake records and the response on a new connection.
    let acceptor = axum_server::tls_rustls::RustlsAcceptor::new(tls)
        .acceptor(axum_server::accept::NoDelayAcceptor::new());
    axum_server::from_tcp(listener)
        .acceptor(acceptor)
        .serve(app.into_make_service())
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn waits_only_for_pending_interface_address() {
        use std::time::Duration;
        let mut attempts = 0;
        let result = bind_when_ready(
            || {
                attempts += 1;
                if attempts == 1 {
                    Err(io::ErrorKind::AddrNotAvailable.into())
                } else {
                    Ok(42)
                }
            },
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        assert_eq!((result, attempts), (42, 2));
        for (kind, budget) in [
            (io::ErrorKind::AddrInUse, Duration::from_secs(3)),
            (io::ErrorKind::PermissionDenied, Duration::from_secs(3)),
            (io::ErrorKind::AddrNotAvailable, Duration::ZERO),
        ] {
            attempts = 0;
            let failure = bind_when_ready::<()>(
                || {
                    attempts += 1;
                    Err(kind.into())
                },
                budget,
            )
            .await
            .unwrap_err();
            assert_eq!(failure.kind(), kind);
            assert_eq!(attempts, 1);
        }
    }
    #[test]
    fn invalid_ids_and_ambiguous_headers_are_rejected() {
        assert!(!valid_id("B/C"));
        assert!(!valid_id(""));
        let mut h = HeaderMap::new();
        h.append("authorization", "first".parse().unwrap());
        h.append("authorization", "second".parse().unwrap());
        assert_eq!(single(&h, "authorization"), None);
    }
    #[test]
    fn journal_recovers_partial_last_line_and_excludes_other_writers() {
        let file = env::temp_dir().join(format!(
            "cp-journal-{}-{}",
            std::process::id(),
            OffsetDateTime::now_utc().unix_timestamp_nanos()
        ));
        fs::write(&file, b"{}\ntruncated").unwrap();
        let lock = open_audit(&file).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"{}\n");
        assert!(open_audit(&file).is_err());
        drop(lock);
        fs::remove_file(file).unwrap();
    }
}

#[cfg(test)]
mod service_tests {
    use super::*;
    #[test]
    fn existing_grants_do_not_permit_service_inventory() {
        let dir = tempfile::tempdir().unwrap();
        let token_file = dir.path().join("token");
        let token = "1".repeat(64);
        fs::write(&token_file, &token).unwrap();
        let mut cfg = json!({"node":"C","version":1,"listen":"127.0.0.1:15432",
 "audit_file":dir.path().join("audit"),"cert_file":"unused","key_file":"unused",
 "callers":[{"source":"A","agent":"controller","token_file":token_file,"read_resources":true,"require_deadline":true}]});
        let mut headers = HeaderMap::new();
        headers.insert("authorization", format!("Bearer {token}").parse().unwrap());
        headers.insert("x-request-id", "2".repeat(32).parse().unwrap());
        let load = |cfg: &Value| Service::load(serde_json::from_value(cfg.clone()).unwrap());
        let status = |s: &Service| s.query(&headers, "services", None, None).0;
        assert_eq!(status(&load(&cfg).unwrap()), StatusCode::FORBIDDEN);
        cfg["callers"][0]["service_inventory"] = json!({"profile":"testC","until":OffsetDateTime::now_utc().unix_timestamp()+300,"sources":["systemd"]});
        assert!(load(&cfg).is_err());
        cfg["version"] = json!(2);
        assert_eq!(status(&load(&cfg).unwrap()), StatusCode::BAD_REQUEST);
        cfg["callers"][0]["agent"] = json!("observer");
        assert!(load(&cfg).is_err());
        cfg["callers"][0]["agent"] = json!("controller");
        cfg["version"] = json!(3);
        cfg["callers"][0]["service_inventory"]["until"] = json!(1);
        assert_eq!(status(&load(&cfg).unwrap()), StatusCode::FORBIDDEN);
    }
}
