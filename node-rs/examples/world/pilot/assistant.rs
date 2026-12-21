//! Optional local front end. The terminal chooses the loopback model. A
//! question may narrow the page's scope; it cannot install an arbitrary grant.
use super::*;
use std::sync::Mutex;

pub struct Local {
    port: u16,
    pub model: String,
    active: Mutex<()>,
}
impl Local {
    pub fn new(port: u16, model: &str) -> Outcome<Self> {
        if port == 0
            || model.is_empty()
            || model.len() > 120
            || !model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_:./".contains(&b))
        {
            return Err(Fault::Invalid("local model"));
        }
        Ok(Self {
            port,
            model: model.into(),
            active: Mutex::new(()),
        })
    }
    fn run(&self, dir: &Path, grant: &Path, question: &str) -> Outcome<Report> {
        let failed = |_: io::Error| Fault::Invalid("assistant_unavailable");
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/resource_assistant.py");
        let mut child = Command::new("python3")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env(
                "CLUSTERPILOT_PILOT_BINARY",
                std::env::current_exe().map_err(failed)?,
            )
            .args(["-B", "-E", "-s", "-X", "utf8"])
            .arg(script)
            .arg(dir)
            .arg(grant)
            .arg("--report")
            .arg("--port")
            .arg(self.port.to_string())
            .arg("--model")
            .arg(&self.model)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(failed)?;
        let sent = child
            .stdin
            .take()
            .ok_or(Fault::Denied)?
            .write_all(question.as_bytes());
        let reply = child.wait_with_output().map_err(failed)?;
        if sent.is_err() || !reply.status.success() || reply.stdout.len() > 32768 {
            return Err(Fault::Invalid("assistant_unavailable"));
        }
        Ok(serde_json::from_slice(&reply.stdout)?)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    at: Stamp,
    question: String,
    scope: Scope,
    generation: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    task: Option<String>,
    answer: Option<String>,
    turns: usize,
    tokens: Option<u64>,
}
impl page::Page {
    pub fn ask(&self, input: Value) -> Outcome<Value> {
        let local = self.assistant.as_ref().ok_or(Fault::Denied)?;
        let _active = local
            .active
            .try_lock()
            .map_err(|_| Fault::Invalid("assistant_busy"))?;
        let request: Question = serde_json::from_value(input)?;
        if request.question.trim().is_empty()
            || request.question.chars().count() > 1000
            || !matches!(request.scope, Scope::View | Scope::Release | Scope::Copy(_))
        {
            return Err(Fault::Denied);
        }
        let home = &self.dir;
        let mut k = Kernel::open(home.join("graph.sqlite"))?;
        let parent = self.authorize()?;
        if request.at != k.stamp(&ctx("editor", "focus", now()))?
            || request.generation != parent.generation
        {
            return Err(Fault::Stale);
        }
        let workspace =
            tempfile::tempdir_in(home).map_err(|_| Fault::Invalid("assistant storage"))?;
        let key = workspace.path().join("assistant.grant");
        let label = format!(
            "local-{}",
            nonce().map_err(|_| Fault::Invalid("assistant identity"))?
        );
        let actor = format!("agent-{label}");
        let ttl = (parent.until - now() - 1).min(110);
        if ttl < 1 {
            return Err(Fault::Denied);
        }
        let grant = issue_file(
            home,
            &mut k,
            &label,
            request.scope,
            ttl,
            &key,
            Some(&parent),
        )
        .map_err(|_| Fault::Denied)?;
        let run = (|| -> Outcome<Value> {
            if grant.until > parent.until
                || grant.generation != parent.generation
                || !grant.granted.iter().all(|key| parent.granted.contains(key))
            {
                return Err(Fault::Stale);
            }
            let report = local.run(home, &key, &request.question)?;
            self.authorize()?;
            let Some(id) = report.task else {
                return Err(Fault::Invalid("assistant_unavailable"));
            };
            let current = Kernel::open(home.join("graph.sqlite"))?;
            let entry = current.task_entry(&Context {
                subject: "reviewer",
                task: &id,
                now: now(),
            })?;
            if entry.actor != actor {
                return Err(Fault::Denied);
            }
            let delivered = report.answer.is_some();
            if let Some(text) = report.answer {
                let client = Context {
                    subject: &actor,
                    task: &id,
                    now: now(),
                };
                current.trace_delivery(&client, text, report.turns, report.tokens)?;
            }
            Ok(
                json!({"status":{"task":id,"outcome":entry.state,"reviewed":entry.review.is_some()},
                "result":{"delivered":delivered}}),
            )
        })();
        revoke(home, &mut k, &actor)?;
        run
    }
}
