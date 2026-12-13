//! The owner can convey one signed, terminal task at a time. The input
//! contains no path, destination, URL, executable or network credential.
use super::*;
use crate::previews::MAX_BYTES;

pub(super) const MAX_FRAME: u64 = MAX_BYTES.div_ceil(3) * 4 + MAX_RECORD * 2;

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Frame {
    Control(Request),
    File(Box<FileCommand>),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum FileCommand {
    Export {
        generation: u64,
        change: String,
        task: String,
    },
    Stage {
        proof: Proof,
        receipt: Box<Receipt>,
        artifact: Option<String>,
    },
}

impl Frame {
    pub(super) fn parse(raw: &[u8]) -> io::Result<Self> {
        let frame: Self = serde_json::from_slice(raw)?;
        require(
            raw.len() <= MAX_RECORD as usize
                || matches!(&frame,Frame::File(f) if matches!(**f,FileCommand::Stage{..})),
        )?;
        Ok(frame)
    }
    pub(super) fn run(self, link: &Link, service: &Service, jobs: &Jobs) -> io::Result<Vec<u8>> {
        let command = match self {
            Self::Control(request) => {
                return Ok(serde_json::to_vec(&link.execute(service, jobs, request)?)?);
            }
            Self::File(copy) => *copy,
        };
        match command {
            FileCommand::Export {
                generation,
                change,
                task,
            } => {
                let proof = link.execute(service, jobs, Request::Offer { generation, change })?;
                require(lower_hex(&task, 32) && proof.statement.receipts.contains_key(&task))?;
                let dir = &jobs.config.spool;
                let receipt: Box<Receipt> = serde_json::from_slice(&regular(
                    &dir.join(format!("{task}.json")),
                    MAX_RECORD,
                )?)?;
                require(
                    receipt.task_id == task
                        && hex_digest(&serde_json::to_vec(&receipt)?)
                            == proof.statement.receipts[&task],
                )?;
                let artifact = if receipt.state == "done" {
                    let raw = regular(&dir.join(format!("{task}.html")), MAX_BYTES)?;
                    require(Some(hex_digest(&raw)) == receipt.sha256)?;
                    Some(STANDARD.encode(raw))
                } else {
                    None
                };
                Ok(serde_json::to_vec(&FileCommand::Stage {
                    proof,
                    receipt,
                    artifact,
                })?)
            }
            FileCommand::Stage {
                proof,
                receipt,
                artifact,
            } => {
                let guard = jobs.access.lock().map_err(|_| invalid("preview lock"))?;
                let (_, last) = link.load()?;
                let mut scope = link.check_peer(proof, Stage::Offered, millis())?;
                require(
                    !link.origin
                        && match last.stage {
                            Stage::Open | Stage::Released => scope.generation > last.generation,
                            Stage::Reserved => {
                                scope.generation == last.generation
                                    && scope.change == last.change
                                    && scope.receipts == last.receipts
                            }
                            _ => false,
                        },
                )?;
                let id = &receipt.task_id;
                let raw = serde_json::to_vec(&receipt)?;
                let digest = hex_digest(&raw);
                let dir = archive_dir(jobs)?;
                private_dir(dir)?;
                require(
                    lower_hex(id, 32)
                        && scope.receipts.get(id) == Some(&digest)
                        && raw.len() <= MAX_RECORD as usize
                        && !jobs.config.spool.join(format!("{id}.json")).try_exists()?
                        && jobs.space_available()?,
                )?;
                let disk = rustix::fs::statvfs(dir)?;
                require(disk.f_bavail.saturating_mul(disk.f_frsize) >= MAX_BYTES + MAX_RECORD)?;
                match (receipt.state.as_str(), artifact) {
                    ("done", Some(data)) => {
                        let data = STANDARD
                            .decode(data)
                            .map_err(|_| invalid("invalid artifact"))?;
                        require(
                            data.len() <= MAX_BYTES as usize
                                && Some(data.len()) == receipt.size
                                && Some(hex_digest(&data)) == receipt.sha256,
                        )?;
                        install(dir, &format!("{id}.html"), &data)?;
                    }
                    ("expired", None) => require(
                        receipt.size.is_none()
                            && receipt.sha256.is_none()
                            && !dir.join(format!("{id}.html")).try_exists()?,
                    )?,
                    _ => return Err(invalid("invalid terminal copy")),
                }
                install(dir, &format!("{id}.json"), &raw)?;
                drop(guard);
                scope.stage = Stage::Staged;
                scope.receipts = Index::from([(id.clone(), digest)]);
                scope.at_ms = millis();
                Ok(serde_json::to_vec(&Proof::sign(scope, &link.key)?)?)
            }
        }
    }
}

fn install(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    // Use only the configured archive. A matching retry has no effect and
    // a conflicting local object is never overwritten.
    let dest = dir.join(name);
    match fs::symlink_metadata(&dest) {
        Ok(_) => require(regular(&dest, bytes.len() as u64)? == bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => journal::replace(dir, name, bytes)?,
        Err(e) => return Err(e),
    }
    require(regular(&dest, bytes.len() as u64)? == bytes)
}
