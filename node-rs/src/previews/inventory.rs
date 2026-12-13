//! Optional local observation of the fixed preview service. The private
//! socket accepts no input. Signing is a separate operation on the host.
use super::{
    Jobs, MAX_BYTES, MAX_JOBS, PROJECT, Receipt, Service,
    handoff::{private_dir, regular},
    hex_digest, invalid, lower_hex, millis,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Write},
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::UnixListener,
    },
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    pub(super) directory: PathBuf,
    pub(super) catalog: String,
    pub(super) source: String,
    pub(super) agent: String,
    pub(super) archive: Option<PathBuf>,
}

#[derive(Default)]
struct Work {
    accepted: BTreeSet<String>,
    unsettled: BTreeSet<String>,
    verified: BTreeMap<String, String>,
    final_receipts: BTreeMap<String, String>,
}

impl Work {
    fn inspect(&mut self, dir: &Path, archive: bool, at: i64) -> io::Result<usize> {
        private_dir(dir)?;
        let mut ids = BTreeSet::new();
        let mut outputs = BTreeSet::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                return Err(invalid("unexpected spool entry"));
            }
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| invalid("invalid entry"))?;
            match name.as_str() {
                ".drain" | ".handoff" if !archive => {
                    regular(&entry.path(), 8192)?;
                    continue;
                }
                #[cfg(feature = "lab-tasks")]
                ".test-hold" if !archive => continue,
                _ => (),
            }
            if let Some(id) = name.strip_suffix(".json").filter(|s| lower_hex(s, 32)) {
                ids.insert(id.to_owned());
            } else if let Some(id) = name.strip_suffix(".html").filter(|s| lower_hex(s, 32)) {
                outputs.insert(id.to_owned());
            } else {
                return Err(invalid("unexpected or uncommitted file"));
            }
            if ids.len() > MAX_JOBS || outputs.len() > MAX_JOBS {
                return Err(invalid("unbounded preview history"));
            }
        }
        if !outputs.is_subset(&ids) {
            return Err(invalid("missing receipt"));
        }
        for id in &ids {
            let r: Receipt =
                serde_json::from_slice(&regular(&dir.join(format!("{id}.json")), 8192)?)?;
            if r.project != PROJECT
                || &r.task_id != id
                || !lower_hex(&r.revision, 64)
                || !lower_hex(&r.accepted_request_id, 32)
                || r.version == 0
                || r.accepted_ms <= 0
                || r.accepted_ms > at
                || r.source.is_empty()
                || r.agent.is_empty()
                || r.finished_ms.is_some_and(|t| t < r.accepted_ms || t > at)
            {
                return Err(invalid("unrecognized preview receipt"));
            }
            if matches!(r.state.as_str(), "done" | "expired")
                && self
                    .final_receipts
                    .insert(id.clone(), hex_digest(&serde_json::to_vec(&r)?))
                    .is_some()
            {
                return Err(invalid("duplicate local receipt"));
            }
            match r.state.as_str() {
                "accepted" | "running" if !archive && r.finished_ms.is_none() => {
                    self.accepted.insert(id.clone());
                }
                "done" if r.finished_ms.is_some() => {
                    let data = regular(&dir.join(format!("{id}.html")), MAX_BYTES)?;
                    if r.sha256 != Some(hex_digest(&data)) || r.size != Some(data.len()) {
                        return Err(invalid("unverified preview artifact"));
                    }
                    // A byte-for-byte match of the HTML alone is insufficient:
                    // the accepting request, caller and final receipt must also match.
                    let revision = hex_digest(&serde_json::to_vec(&r)?);
                    if self
                        .verified
                        .insert(format!("preview-{id}"), revision)
                        .is_some()
                    {
                        return Err(invalid("ambiguous local preview identity"));
                    }
                }
                "expired"
                    if !outputs.contains(id)
                        && r.size.is_none()
                        && r.sha256.is_none()
                        && matches!((r.deadline_ms,r.finished_ms),(Some(end),Some(done)) if r.accepted_ms < end && end <= done) =>
                    {}
                _ if !archive => {
                    self.unsettled.insert(id.clone());
                }
                _ => return Err(invalid("archive has no final matching receipt")),
            }
        }
        Ok(ids.len())
    }
}

// Reuse the inventory validator. A transfer covers every local receipt,
// including negative receipts for tasks whose admission deadline expired.
pub(super) fn settled(dir: &Path, archive: bool) -> io::Result<BTreeMap<String, String>> {
    let mut work = Work::default();
    let count = work.inspect(dir, archive, millis())?;
    if !work.accepted.is_empty() || !work.unsettled.is_empty() || work.final_receipts.len() != count
    {
        return Err(invalid("unfinished preview work"));
    }
    Ok(work.final_receipts)
}

fn snapshot(service: &Service, jobs: &Jobs, binding: &Binding) -> io::Result<Vec<u8>> {
    let _guard = jobs
        .access
        .lock()
        .map_err(|_| invalid("preview state busy"))?;
    let transfer = super::transfer::current(jobs)?;
    let at = millis();
    let spool = &jobs.config.spool;
    let draining = transfer.frozen() || spool.join(".drain").try_exists()?;
    let mut work = Work::default();
    let count = work.inspect(spool, false, at)?;
    if let Some(archive) = &binding.archive {
        work.inspect(archive, true, at)?;
    }
    let handoff = transfer.progress(jobs)?;
    let now = millis();
    if !(at..=at + 5000).contains(&now)
        || draining != (transfer.frozen() || spool.join(".drain").try_exists()?)
    {
        return Err(invalid("preview observation changed"));
    }
    let approved = service.identities.iter().any(|i| {
        let c = &i.caller;
        c.preview_submit
            && c.source == binding.source
            && c.agent == binding.agent
            && c.expires_unix.is_none_or(|t| t > now / 1000 + 76)
    });
    let approved = approved
        && jobs.config.transfer.as_ref().is_none_or(|cfg| {
            !transfer.activated() || cfg.reviewer_authorized(service, now / 1000 + 76)
        });
    if approved && !transfer.retired() {
        let revision = hex_digest(&serde_json::to_vec(&(
            "preview-build-v1",
            &jobs.config.sha256,
            &binding.source,
            &binding.agent,
        ))?);
        work.verified.insert("preview-build".into(), revision);
    }
    let free = approved
        && !transfer.standby_for_binding(jobs)
        && !draining
        && count < MAX_JOBS
        && work.accepted.is_empty()
        && work.unsettled.is_empty()
        && jobs.space_available()?;
    // Order is the canonical mesh.Inventory wire format verified by the signer.
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Observation<'a> {
        node: &'a str,
        catalog: &'a str,
        observed_at_ms: i64,
        draining: bool,
        free_slots: u8,
        accepted: BTreeSet<String>,
        unsettled: BTreeSet<String>,
        verified: BTreeMap<String, String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        handoff: Option<super::transfer::Progress<'a>>,
    }
    Ok(serde_json::to_vec(&Observation {
        node: &service.node,
        catalog: &binding.catalog,
        observed_at_ms: at,
        draining,
        free_slots: u8::from(free),
        accepted: work.accepted,
        unsettled: work.unsettled,
        verified: work.verified,
        handoff,
    })?)
}

pub(crate) fn serve_local(service: &Arc<Service>) -> io::Result<()> {
    let Some(jobs) = &service.previews else {
        return Ok(());
    };
    let Some(binding) = &jobs.config.inventory else {
        return Ok(());
    };
    if !lower_hex(&binding.catalog, 64)
        || !crate::valid_id(&binding.source)
        || !crate::valid_id(&binding.agent)
    {
        return Err(invalid("invalid preview inventory binding"));
    }
    let mut roots = vec![];
    for dir in [
        Some(&binding.directory),
        Some(&jobs.config.spool),
        binding.archive.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        private_dir(dir)?;
        let path = dir.canonicalize()?;
        if roots
            .iter()
            .any(|r: &PathBuf| path.starts_with(r) || r.starts_with(&path))
        {
            return Err(invalid("separate private inventory directories required"));
        }
        roots.push(path);
    }
    let lock = File::open(&binding.directory)?;
    lock.try_lock().map_err(io::Error::from)?;
    let socket = binding.directory.join("inventory.sock");
    match fs::symlink_metadata(&socket) {
        Ok(m)
            if m.file_type().is_socket() && m.uid() == lock.metadata()?.uid() && m.nlink() == 1 =>
        {
            fs::remove_file(&socket)?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        _ => return Err(invalid("unexpected inventory entry")),
    }
    let local = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
    let service = Arc::clone(service);
    thread::Builder::new()
        .name("preview-local".into())
        .spawn(move || {
            let _lock = lock;
            let jobs = service.previews.as_ref().expect("preview configured");
            let binding = jobs
                .config
                .inventory
                .as_ref()
                .expect("inventory configured");
            for stream in local.incoming() {
                let Ok(mut stream) = stream else { break };
                if let Ok(raw) = snapshot(&service, jobs, binding)
                    && stream
                        .set_write_timeout(Some(Duration::from_millis(500)))
                        .is_ok()
                {
                    let _ = stream.write_all(&raw);
                }
            }
        })?;
    Ok(())
}
