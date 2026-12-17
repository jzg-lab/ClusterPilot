//! Opt-in offline UI packager. It reads a single locally pinned input at
//! startup, never accepts code, paths or URLs, and only writes its private spool.
use super::{Service, deadline, invalid, single, valid_hex};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
};
use time::OffsetDateTime;

mod handoff;
pub(crate) use handoff::inspect;
mod inventory;
mod transfer;
pub(crate) use transfer::{control, initialize};
pub(crate) fn serve_local(service: &Arc<Service>) -> io::Result<()> {
    inventory::serve_local(service)?;
    transfer::serve(service)
}

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_JOBS: usize = 16;
const STYLE: &str = r#"<link rel="stylesheet" href="/style.css">"#;
const SCRIPT: &str = r#"<script type="module" src="/static/app.js"></script>"#;
const PROJECT: &str = "clusterpilot-ui";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    manifest_file: PathBuf,
    sha256: String,
    spool: PathBuf,
    inventory: Option<inventory::Binding>,
    transfer: Option<transfer::Config>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    index: String,
    css: String,
    source: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    project: String,
    task_id: String,
    revision: String,
    source: String,
    agent: String,
    accepted_request_id: String,
    version: u64,
    state: String,
    accepted_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    deadline_ms: Option<i64>,
    finished_ms: Option<i64>,
    sha256: Option<String>,
    size: Option<usize>,
}
pub struct Jobs {
    config: Config,
    inputs: Inputs,
    _lock: File,
    access: Mutex<()>,
    link: Option<transfer::Link>,
}
fn hex_digest(data: &[u8]) -> String {
    digest(&SHA256, data)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn millis() -> i64 {
    (OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}
fn lower_hex(value: &str, size: usize) -> bool {
    valid_hex(value, size) && !value.bytes().any(|b| b.is_ascii_uppercase())
}
fn limited(path: PathBuf, max: u64) -> io::Result<Vec<u8>> {
    let mut result = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut result)?;
    if result.len() as u64 > max {
        return Err(invalid("oversized preview file"));
    }
    Ok(result)
}
impl Inputs {
    fn parse(config: &Config) -> io::Result<Self> {
        let data = limited(config.manifest_file.clone(), MAX_BYTES)?;
        if hex_digest(&data) != config.sha256 {
            return Err(invalid("preview input digest mismatch"));
        }
        let input: Self = serde_json::from_slice(&data)?;
        if input.index.matches(STYLE).count() != 1
            || input.index.matches(SCRIPT).count() != 1
            || input.css.to_ascii_lowercase().contains("</style")
            || input.source.to_ascii_lowercase().contains("</script")
            || input.css.is_empty()
            || input.source.is_empty()
        {
            return Err(invalid("invalid preview inputs"));
        }
        Ok(input)
    }
    fn package(&self) -> Vec<u8> {
        self.index
            .replacen(
                SCRIPT,
                &format!("<script type=\"module\">{}</script>", self.source),
                1,
            )
            .replacen(STYLE, &format!("<style>{}</style>", self.css), 1)
            .into_bytes()
    }
}
impl Jobs {
    pub fn open(config: Config, node: &str) -> io::Result<Self> {
        let inputs = Inputs::parse(&config)?;
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&config.spool)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e);
        }
        let metadata = fs::symlink_metadata(&config.spool)?;
        if !metadata.is_dir() || metadata.permissions().mode() & 0o077 != 0 {
            return Err(invalid("private preview directory required"));
        }
        let lock = File::open(&config.spool)?;
        lock.try_lock().map_err(io::Error::from)?;
        let jobs = Self {
            link: transfer::Link::open(&config, node)?,
            config,
            inputs,
            _lock: lock,
            access: Mutex::new(()),
        };
        jobs.discard_uncommitted()?;
        for id in jobs.ids()? {
            let mut r = jobs.get(&id)?;
            if matches!(r.state.as_str(), "accepted" | "running") {
                // Interrupted work is never replayed implicitly, even if an uncommitted file exists.
                r.state = "interrupted".to_owned();
                r.finished_ms = Some(millis());
                jobs.save(&r)?;
            }
        }
        Ok(jobs)
    }
    // Called only after acquiring the exclusive spool lock, before any
    // worker can run. A scratch file was never the committed receipt.
    fn discard_uncommitted(&self) -> io::Result<()> {
        for entry in fs::read_dir(&self.config.spool)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(stem) = name
                .to_str()
                .and_then(|s| s.strip_prefix('.'))
                .and_then(|s| s.strip_suffix(".tmp"))
            else {
                continue;
            };
            let Some((id, kind)) = stem.split_once('.') else {
                continue;
            };
            if lower_hex(id, 32) && matches!(kind, "json" | "html") {
                handoff::regular(&entry.path(), MAX_BYTES)?;
                fs::remove_file(entry.path())?;
            }
        }
        self._lock.sync_all()
    }
    fn ids(&self) -> io::Result<Vec<String>> {
        let mut ids = Vec::new();
        for entry in fs::read_dir(&self.config.spool)? {
            let name = entry?.file_name();
            if let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")) {
                if !lower_hex(id, 32) {
                    return Err(invalid("unknown preview receipt"));
                }
                ids.push(id.to_owned());
            }
        }
        Ok(ids)
    }
    fn get(&self, id: &str) -> io::Result<Receipt> {
        let r: Receipt = serde_json::from_slice(&handoff::regular(
            &self.config.spool.join(format!("{id}.json")),
            8192,
        )?)?;
        if r.task_id != id || r.project != PROJECT {
            return Err(invalid("preview receipt mismatch"));
        }
        Ok(r)
    }
    fn write(&self, file: &str, data: &[u8]) -> io::Result<()> {
        let dir = &self.config.spool;
        let pending = dir.join(format!(".{file}.tmp"));
        let mut f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&pending)?;
        f.write_all(data)?;
        f.sync_all()?;
        fs::rename(pending, dir.join(file))?;
        File::open(dir)?.sync_all()
    }
    fn save(&self, r: &Receipt) -> io::Result<()> {
        self.write(&format!("{}.json", r.task_id), &serde_json::to_vec(r)?)
    }
    fn space_available(&self) -> io::Result<bool> {
        let disk = rustix::fs::statvfs(&self.config.spool)?;
        Ok(disk.f_bavail.saturating_mul(disk.f_frsize) >= 64 * 1024 * 1024)
    }
    fn build(&self, r: &mut Receipt) -> io::Result<()> {
        r.state = "running".into();
        self.save(r)?;
        #[cfg(feature = "lab-tasks")]
        {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(150);
            while self.config.spool.join(".test-hold").try_exists()? {
                if r.deadline_ms.is_some_and(|t| millis() >= t) {
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    return Err(invalid("test pause timed out"));
                }
                thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        // Do not begin the work if a saved admission waited past its cutoff.
        if millis() < r.accepted_ms {
            return Err(invalid("clock moved backwards"));
        }
        if r.deadline_ms.is_some_and(|t| millis() >= t) {
            r.state = "expired".into();
            return Ok(());
        }
        let data = self.inputs.package();
        let name = format!("{}.html", r.task_id);
        self.write(&name, &data)?;
        let saved = limited(self.config.spool.join(name), MAX_BYTES)?;
        if saved != data {
            return Err(invalid("artifact verification failed"));
        }
        r.sha256 = Some(hex_digest(&saved));
        r.size = Some(data.len());
        r.state = "done".into();
        Ok(())
    }
    fn perform(self: Arc<Self>, mut r: Receipt) {
        if let Err(err) = self.build(&mut r) {
            eprintln!("preview build error: {}", err.kind());
            r.state = "failed".into();
        }
        r.finished_ms = Some(millis());
        if let Err(err) = self.save(&r) {
            eprintln!("preview receipt unavailable: {}", err.kind());
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Submit,
    Read,
    Download,
}
impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Submit => "preview_submit",
            Self::Read => "preview_read",
            Self::Download => "preview_download",
        }
    }
}

fn handle(
    service: &Service,
    headers: &HeaderMap,
    id: &str,
    action: Action,
) -> io::Result<Response> {
    let request = single(headers, "x-request-id")
        .filter(|s| valid_hex(s, 32))
        .unwrap_or("");
    let error = |status, reason: &str| {
        (status, Json(json!({"error":reason,"request_id":request}))).into_response()
    };
    let caller = service.identify(headers);
    let at = OffsetDateTime::now_utc();
    let log = |result: &str| {
        service.record(json!({"at":at.format(&time::format_description::well_known::Rfc3339).unwrap(),
        "request_id":request,"task_id":if lower_hex(id,32){id}else{""},"node":service.node,"action":action.label(),
        "version":service.version,"result":result,"source":caller.map(|c|&c.source),"agent":caller.map(|c|&c.agent)}))
    };
    let reject = |status, reason: &str| -> io::Result<Response> {
        log(reason)?;
        Ok(error(status, reason))
    };
    let Some(c) = caller else {
        return reject(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let allowed = |time| {
        service.allows_job(
            c,
            action == Action::Submit,
            if action == Action::Submit {
                c.preview_submit
            } else {
                c.preview_read
            },
            time,
        )
    };
    if !allowed(at.unix_timestamp()) {
        return reject(StatusCode::FORBIDDEN, "forbidden");
    }
    if request.is_empty() || !lower_hex(id, 32) {
        return reject(StatusCode::BAD_REQUEST, "invalid_identifier");
    }
    let Some(jobs) = &service.previews else {
        return reject(StatusCode::NOT_FOUND, "disabled");
    };
    let _guard = jobs
        .access
        .lock()
        .map_err(|_| io::Error::other("preview storage unavailable"))?;
    let transfer = transfer::current(jobs)?;
    if transfer.retired() {
        return reject(StatusCode::FORBIDDEN, "provider_retired");
    }
    let revision = single(headers, "x-preview-revision").unwrap_or("");
    if action == Action::Submit && !lower_hex(revision, 64) {
        return reject(StatusCode::BAD_REQUEST, "revision_required");
    }
    let reply =
        |code, r: &Receipt| (code, Json(json!({"request_id":request,"receipt":r}))).into_response();
    if action != Action::Submit && !transfer.readable(jobs, id, c) {
        return reject(StatusCode::FORBIDDEN, "forbidden");
    }
    let archive = transfer.archive(jobs, id)?;
    let record = if let Some((ref receipt, _)) = archive {
        Ok(receipt.clone())
    } else {
        jobs.get(id)
    };
    match record {
        Ok(r) => {
            if action == Action::Submit
                && (r.source != c.source || r.agent != c.agent || r.revision != revision)
            {
                return reject(StatusCode::CONFLICT, "task_conflict");
            }
            if action == Action::Download {
                if r.state != "done" {
                    return reject(StatusCode::CONFLICT, "not_ready");
                }
                let origin = archive.as_ref().map_or(&jobs.config.spool, |(_, dir)| dir);
                let data = handoff::regular(&origin.join(format!("{id}.html")), MAX_BYTES)?;
                if Some(data.len()) != r.size || Some(hex_digest(&data)) != r.sha256 {
                    return reject(StatusCode::CONFLICT, "artifact_mismatch");
                }
                log("downloaded")?;
                return Ok((
                    [
                        (header::CONTENT_TYPE, "application/octet-stream"),
                        (
                            header::CONTENT_DISPOSITION,
                            "attachment; filename=\"clusterpilot-preview.html\"",
                        ),
                        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                    ],
                    data,
                )
                    .into_response());
            }
            log("existing")?;
            return Ok(reply(StatusCode::OK, &r));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    if action != Action::Submit {
        return reject(StatusCode::NOT_FOUND, "not_found");
    }
    let cutoff = match deadline::parse(headers, millis()) {
        Ok(ms) if ms > millis() => ms,
        Ok(_) => return reject(StatusCode::REQUEST_TIMEOUT, "request_expired"),
        Err((code, reason)) => return reject(code, reason),
    };
    if jobs.config.sha256 != revision {
        return reject(StatusCode::CONFLICT, "unknown_revision");
    }
    if transfer.frozen()
        || transfer.held(jobs, c)
        || jobs.config.spool.join(".drain").try_exists()?
    {
        return reject(StatusCode::SERVICE_UNAVAILABLE, "draining");
    }
    let ids = jobs.ids()?;
    if ids.len() >= MAX_JOBS {
        return reject(StatusCode::TOO_MANY_REQUESTS, "capacity");
    }
    for active in ids {
        if matches!(jobs.get(&active)?.state.as_str(), "accepted" | "running") {
            return reject(StatusCode::TOO_MANY_REQUESTS, "busy");
        }
    }
    if !jobs.space_available()? {
        return reject(StatusCode::INSUFFICIENT_STORAGE, "disk");
    }
    let accepted = millis();
    if !allowed(accepted / 1000) {
        return reject(StatusCode::FORBIDDEN, "forbidden");
    }
    let cutoff = cutoff.min(
        c.expires_unix
            .map(|t| t.saturating_mul(1000))
            .unwrap_or(i64::MAX),
    );
    if cutoff <= accepted {
        return reject(StatusCode::REQUEST_TIMEOUT, "request_expired");
    }
    let r = Receipt {
        project: PROJECT.into(),
        task_id: id.into(),
        revision: revision.into(),
        accepted_request_id: request.into(),
        source: c.source.clone(),
        agent: c.agent.clone(),
        version: service.version,
        state: "accepted".into(),
        accepted_ms: accepted,
        deadline_ms: Some(cutoff),
        finished_ms: None,
        sha256: None,
        size: None,
    };
    log("admission_checked")?;
    jobs.save(&r)?;
    let worker = Arc::clone(jobs);
    let work = r.clone();
    if let Err(e) = thread::Builder::new()
        .name("cp-preview".into())
        .spawn(move || worker.perform(work))
    {
        let mut failed = r;
        failed.state = "failed".into();
        failed.finished_ms = Some(millis());
        jobs.save(&failed)?;
        return Err(e);
    }
    Ok(reply(StatusCode::ACCEPTED, &r))
}

async fn process(s: Arc<Service>, h: HeaderMap, id: String, a: Action) -> Response {
    let req = single(&h, "x-request-id")
        .filter(|s| valid_hex(s, 32))
        .unwrap_or("")
        .to_owned();
    let mut response = match tokio::task::spawn_blocking(move || handle(&s, &h, &id, a)).await {
        Ok(Ok(response)) => response,
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":"preview_unavailable","request_id":req})),
        )
            .into_response(),
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    if !req.is_empty() {
        response
            .headers_mut()
            .insert("x-request-id", req.parse().unwrap());
    }
    response
}
pub async fn submit(
    State(s): State<Arc<Service>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    process(s, h, id, Action::Submit).await
}
pub async fn read(State(s): State<Arc<Service>>, h: HeaderMap, Path(id): Path<String>) -> Response {
    process(s, h, id, Action::Read).await
}
pub async fn download(
    State(s): State<Arc<Service>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    process(s, h, id, Action::Download).await
}
