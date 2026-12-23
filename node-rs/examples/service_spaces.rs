//! Isolated service-discovery lab. The launcher owns the only approved
//! source. This example is not built into the web reader or a device agent.
use clusterpilot_node::{
    cognition::*,
    support::{nonce, valid_id},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead, Write},
    path::Path,
};

#[path = "services/registry.rs"]
mod registry;
use registry::{Report, Snapshot};

const SAMPLE: Id = 32;
const LINUX: Id = 90;
const TTL: i64 = 900;
const PROJECTS: [Id; 3] = [1, 2, 3];

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}
fn ctx<'a>(subject: &'a str, task: &'a str) -> Context<'a> {
    Context {
        subject,
        task,
        now: now(),
    }
}
fn token() -> Outcome<String> {
    nonce().map_err(|_| Fault::Conflict)
}
fn policy(subject: &str, write: bool, audit: bool) -> Policy {
    Policy {
        subject: subject.into(),
        version: 1,
        issued: 1,
        until: i64::MAX,
        objects: None,
        relations: None,
        fields: None,
        wiki: true,
        evidence: true,
        write,
        editable: None,
        confirm: write && !audit,
        audit,
    }
}
fn attribute(object: Id, field: &str, value: Value) -> Fact {
    Fact::Attribute {
        object,
        field: field.into(),
        value,
        unit: None,
    }
}
fn seed(k: &mut Kernel, profile: &str) -> Outcome<()> {
    for grant in [
        policy("viewer", false, false),
        policy("registry", true, true),
        policy("owner", true, false),
        policy("review", false, true),
        policy("successor", false, false),
    ] {
        k.install(&grant)?;
    }
    let c = ctx("owner", "bootstrap");
    let mut base: Vec<Fact> =
        serde_json::from_str(include_str!("../../deploy/web/workspace/project.json"))?;
    for (id, name) in [(2, "客户相册"), (3, "工作室官网")] {
        base.push(Fact::object(id, Class::Entity("project".into()), name));
        base.push(Fact::Layer {
            object: id,
            layer: "projects".into(),
        });
    }
    if profile != "sample" {
        base.push(Fact::object(
            LINUX,
            Class::Entity("device".into()),
            "隔离 Linux",
        ));
        base.push(Fact::Layer {
            object: LINUX,
            layer: "hosts".into(),
        });
        base.push(attribute(LINUX, "设备编号", json!("Lab")));
        base.push(attribute(LINUX, "设备职责", json!("隔离验证")));
    }
    base.push(attribute(1, "实验来源", json!(profile)));
    k.apply(
        &c,
        &Batch {
            at: k.stamp(&c)?,
            evidence: "隔离实验 · 项目快照副本与合成业务项目".into(),
            changes: base.into_iter().map(Edit::Put).collect(),
        },
    )?;
    Ok(())
}

fn details(k: &mut Kernel, id: Id) -> Outcome<BTreeMap<String, Value>> {
    let c = ctx("viewer", "resume");
    let object = Reference {
        id,
        at: k.stamp(&c)?,
    };
    let answer = k.query(
        &c,
        Query::Details {
            object,
            wiki: false,
        },
    )?;
    Ok(answer
        .fields
        .into_iter()
        .filter_map(|(name, f)| match f.value?.fact {
            Fact::Attribute { value, .. } if !f.conflict => Some((name, value)),
            _ => None,
        })
        .collect())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActionRequest {
    op: String,
    at: Stamp,
    device: Id,
    request: Option<String>,
    services: Vec<Id>,
    projects: Vec<Id>,
}
struct Lab {
    kernel: Kernel,
    profile: String,
    device: Id,
    until: i64,
    cached: Option<(Stamp, Snapshot)>,
}
impl Lab {
    fn open(path: &Path, profile: String, until: i64) -> Outcome<Self> {
        if !valid_id(&profile) || until <= now() {
            return Err(Fault::Denied);
        }
        let device = if profile == "sample" { SAMPLE } else { LINUX };
        let new = !path.exists();
        let mut kernel = Kernel::open(path)?;
        if new {
            seed(&mut kernel, &profile)?
        }
        if details(&mut kernel, 1)?.get("实验来源") != Some(&json!(profile)) {
            return Err(Fault::Denied);
        }
        Ok(Self {
            kernel,
            profile,
            device,
            until,
            cached: None,
        })
    }
    fn live(&self) -> Outcome<Stamp> {
        if now() >= self.until {
            return Err(Fault::Denied);
        }
        self.kernel.stamp(&ctx("viewer", "view"))
    }
    fn snapshot(&mut self) -> Outcome<Snapshot> {
        let at = self.live()?;
        if let Some((cached, value)) = &self.cached
            && *cached == at
            && (value.fixture
                || now() < value.observed + TTL
                || !value.items.iter().any(|row| row.current))
        {
            return Ok(value.clone());
        }
        let value = Snapshot::restore(&mut self.kernel, self.device)?;
        if self.live()? != at {
            return Err(Fault::Stale);
        }
        self.cached = Some((at, value.clone()));
        Ok(value)
    }
    fn check(&mut self, a: &ActionRequest) -> Outcome<Snapshot> {
        if a.at != self.live()? {
            return Err(Fault::Stale);
        }
        if a.device != self.device {
            return Err(Fault::Denied);
        }
        let state = self.snapshot()?;
        if state.request != a.request {
            return Err(Fault::Stale);
        }
        match a.op.as_str() {
            "inspect" if a.services.is_empty() && a.projects.is_empty() => (),
            "assign" | "skip" => state.validate(a)?,
            _ => return Err(Fault::Denied),
        }
        Ok(state)
    }
    fn read(&mut self, input: Value, actor: &str) -> Outcome<Value> {
        let c = ctx(actor, "view");
        let request = serde_json::from_value::<Request>(input)?;
        match request {
            Request::Read(_)
            | Request::Map(_)
            | Request::Levels
            | Request::Project(_)
            | Request::Atlas(_)
            | Request::Patterns(_)
            | Request::PatternsWithout { .. } => {
                Ok(serde_json::to_value(self.kernel.dispatch(&c, request)?)?)
            }
            _ => Err(Fault::Denied),
        }
    }
    fn call(&mut self, input: Value) -> Outcome<Value> {
        let at = self.live()?;
        if input == "workspace" {
            let scan = self.snapshot()?;
            let until = if !scan.fixture && scan.items.iter().any(|i| i.current) {
                self.until.min(scan.observed + TTL)
            } else {
                self.until
            };
            return Ok(
                json!({"at":at,"focus":1,"demo":false,"published":true,"until":until,"discovery":scan}),
            );
        }
        if let Some(args) = input.get("service") {
            let a: ActionRequest = serde_json::from_value(args.clone())?;
            let state = self.check(&a)?;
            let is_read = a.op == "inspect";
            if is_read && !input.get("report").is_some_and(Value::is_object) {
                return Ok(json!({"collect":true}));
            }
            let task = token()?;
            let subject = if is_read { "registry" } else { "owner" };
            let c = ctx(subject, &task);
            self.kernel.begin_task(&c)?;
            let result = if is_read {
                let report = serde_json::from_value::<Report>(input["report"].clone());
                report
                    .map_err(Fault::from)
                    .and_then(|report| state.ingest(&mut self.kernel, &c, &self.profile, report))
            } else {
                state.answer(&mut self.kernel, &c, &a)
            };
            let reviewer = ctx("review", &task);
            self.kernel.end_task(
                &reviewer,
                if result.is_ok() {
                    TaskState::Completed
                } else {
                    TaskState::Incomplete
                },
            )?;
            let (message, source) = result?;
            // Evidence comes from the input report or the exact user's
            // choice, never by reading back a newly written graph edge.
            let mut proofs = BTreeSet::new();
            for record in source {
                let key = record.key();
                let obs = Observation {
                    record,
                    source: format!("{subject}/{task}"),
                    observed: c.now,
                    until: self.until,
                };
                if self.kernel.observe(&obs, now()).is_ok() {
                    proofs.insert(key);
                }
            }
            let review = self.kernel.review_current(&reviewer, &proofs)?;
            let verified = review
                .review
                .findings
                .iter()
                .filter(|f| matches!(f.verdict, Verdict::Consistent))
                .count();
            let count = review.review.findings.len();
            return Ok(json!({"message":message,"task":task,"verified":verified,"checked":count}));
        }
        self.read(input, "viewer")
    }
}

fn response(result: Outcome<Value>) -> Value {
    result.unwrap_or_else(|err| {
        json!({"error":match err{
            Fault::Denied=>"denied",Fault::Stale=>"stale",Fault::Conflict=>"conflict",
            Fault::Storage(_)=>"storage_unavailable",_=>"invalid_request"
        }})
    })
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [dir, profile, until] = args.as_slice() else {
        return Err("use scripts/service_spaces.py".into());
    };
    let path = Path::new(dir).join("services.sqlite");
    let mut lab = Lab::open(&path, profile.clone(), until.parse()?)?;
    let mut out = io::stdout().lock();
    // Only this private pipe accepts a collector report. The HTTP adapter
    // rejects reports, developer journal access and arbitrary graph writes.
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.len() > 524288 {
            return Err("input too large".into());
        }
        let result = serde_json::from_str::<Value>(&line)
            .map_err(Fault::from)
            .and_then(|v| {
                // A separately launched reader may have been granted one
                // inspection. Reopen on an explicit refresh, never replay
                // an old user choice against a different revision.
                if v == "workspace" && matches!(lab.live(), Err(Fault::Stale)) {
                    lab = Lab::open(&path, profile.clone(), lab.until)?;
                }
                if let Some(id) = v.get("audit").and_then(Value::as_str) {
                    let r = ctx("review", id);
                    let task = lab.kernel.task_entry(&r)?;
                    let journal = lab.kernel.journal(&r)?;
                    return Ok(json!({"entry":task,"journal":journal}));
                }
                if let Some(input) = v.get("successor") {
                    lab.live()?;
                    if input == "workspace" {
                        let at = lab.kernel.stamp(&ctx("successor", "view"))?;
                        return Ok(json!({"at":at}));
                    }
                    return lab.read(input.clone(), "successor");
                }
                lab.call(v)
            });
        writeln!(out, "{}", response(result))?;
        out.flush()?;
    }
    Ok(())
}
