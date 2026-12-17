//! Non-default isolation exercise. Runs a single fixed calculation and holds
//! a local receipt after the request ends. No shell, paths or arbitrary input.
use super::{Service, valid_hex};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};
use time::OffsetDateTime;

const STEPS: u64 = 6;
const MAX_RECEIPTS: usize = 32;

#[derive(Clone, Serialize, Deserialize)]
struct Receipt {
    task_id: String,
    source: String,
    agent: String,
    policy_version: u64,
    state: String,
    accepted_unix_ms: i128,
    finished_unix_ms: Option<i128>,
    steps: u64,
    result: Option<u64>,
}

pub struct Lab {
    dir: PathBuf,
    _lock: File,
    files: Mutex<()>,
}

impl Lab {
    pub fn open(dir: PathBuf) -> io::Result<Self> {
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&dir)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e);
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(dir.join(".lock"))?;
        lock.try_lock().map_err(io::Error::from)?;
        let lab = Self {
            dir,
            _lock: lock,
            files: Mutex::new(()),
        };
        for item in fs::read_dir(&lab.dir)? {
            let name = item?.file_name();
            let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")) else {
                continue;
            };
            if !valid_hex(id, 32) {
                continue;
            }
            if let Some(mut receipt) = lab.get(id)?
                && matches!(receipt.state.as_str(), "accepted" | "running")
            {
                // A process failure must not silently re-run a task.
                receipt.state = "interrupted".into();
                lab.save(&receipt)?;
            }
        }
        Ok(lab)
    }

    fn get(&self, id: &str) -> io::Result<Option<Receipt>> {
        match fs::read(self.dir.join(format!("{id}.json"))) {
            Ok(raw) => {
                let receipt: Receipt = serde_json::from_slice(&raw)?;
                if receipt.task_id != id {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "task ID does not match its receipt",
                    ));
                }
                Ok(Some(receipt))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn save(&self, receipt: &Receipt) -> io::Result<()> {
        let id = &receipt.task_id;
        let side = self.dir.join(format!(".{id}.tmp"));
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&side)?;
        serde_json::to_writer(&mut file, receipt)?;
        file.flush()?;
        file.sync_all()?;
        fs::rename(side, self.dir.join(format!("{id}.json")))?;
        File::open(&self.dir)?.sync_all()
    }

    fn run(&self, mut receipt: Receipt) -> io::Result<()> {
        let mut sum = 0;
        for step in 1..=STEPS {
            thread::sleep(Duration::from_millis(750));
            sum += step * step;
            let _guard = self
                .files
                .lock()
                .map_err(|_| io::Error::other("task storage unavailable"))?;
            receipt.steps = step;
            receipt.state = if step == STEPS {
                receipt.result = Some(sum);
                receipt.finished_unix_ms = Some(now());
                "done"
            } else {
                "running"
            }
            .into();
            self.save(&receipt)?;
        }
        Ok(())
    }
}

fn now() -> i128 {
    OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000
}

fn error(status: StatusCode, reason: &str) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"error": reason})),
    )
        .into_response()
}

fn handle_inner(
    service: Arc<Service>,
    headers: HeaderMap,
    id: String,
    create: bool,
) -> io::Result<Response> {
    let Some(caller) = service.identify(&headers) else {
        return Ok(error(StatusCode::UNAUTHORIZED, "unauthenticated"));
    };
    if !service.allows_job(
        caller,
        create,
        if create {
            caller.lab_submit
        } else {
            caller.lab_read
        },
        OffsetDateTime::now_utc().unix_timestamp(),
    ) {
        return Ok(error(StatusCode::FORBIDDEN, "forbidden"));
    }
    if !valid_hex(&id, 32) || id.bytes().any(|b| b.is_ascii_uppercase()) {
        return Ok(error(StatusCode::BAD_REQUEST, "invalid_task_id"));
    }
    let Some(lab) = &service.lab else {
        return Ok(error(StatusCode::NOT_FOUND, "not_found"));
    };
    let _guard = lab
        .files
        .lock()
        .map_err(|_| io::Error::other("task storage unavailable"))?;
    if let Some(receipt) = lab.get(&id)? {
        if create && (receipt.source != caller.source || receipt.agent != caller.agent) {
            return Ok(error(StatusCode::CONFLICT, "task_id_conflict"));
        }
        return Ok((
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(receipt),
        )
            .into_response());
    }
    if !create {
        return Ok(error(StatusCode::NOT_FOUND, "not_found"));
    }
    // Local opt-in fixture only. Receipts remain readable and repeated
    // submissions above return the existing receipt during the drain.
    if lab.dir.join(".drain").try_exists()? {
        return Ok(error(StatusCode::SERVICE_UNAVAILABLE, "draining"));
    }
    let entries = fs::read_dir(&lab.dir)?.collect::<Result<Vec<_>, _>>()?;
    if entries
        .iter()
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "json"))
        .count()
        >= MAX_RECEIPTS
    {
        return Ok(error(StatusCode::TOO_MANY_REQUESTS, "test_capacity"));
    }
    let receipt = Receipt {
        task_id: id,
        source: caller.source.clone(),
        agent: caller.agent.clone(),
        policy_version: service.version,
        state: "accepted".into(),
        accepted_unix_ms: now(),
        finished_unix_ms: None,
        steps: 0,
        result: None,
    };
    lab.save(&receipt)?;
    // Once persisted, a lost HTTP response has no effect on execution.
    let for_worker = receipt.clone();
    let work = Arc::clone(lab);
    thread::spawn(move || {
        if let Err(err) = work.run(for_worker) {
            eprintln!("lab task status could not be persisted: {}", err.kind());
        }
    });
    Ok((
        StatusCode::ACCEPTED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(receipt),
    )
        .into_response())
}

async fn handle(service: Arc<Service>, headers: HeaderMap, id: String, create: bool) -> Response {
    match tokio::task::spawn_blocking(move || handle_inner(service, headers, id, create)).await {
        Ok(Ok(reply)) => reply,
        _ => error(StatusCode::SERVICE_UNAVAILABLE, "task_storage_unavailable"),
    }
}

pub async fn read(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    handle(service, headers, id, false).await
}

pub async fn submit(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    handle(service, headers, id, true).await
}
