use clusterpilot_node::{
    cognition::*,
    support::{nonce, valid_id},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

mod registry;
use registry::{Report, Snapshot};

const TTL: i64 = 900;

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
    new_project: Option<String>,
}
struct Workspace {
    kernel: Kernel,
    profile: String,
    device: Id,
    until: i64,
    cached: Option<(Stamp, Snapshot)>,
    live_node: Option<String>,
}
impl Workspace {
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
        let value = Snapshot::restore(
            &mut self.kernel,
            self.device,
            self.live_node.is_some(),
            self.profile == "sample",
        )?;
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
            "inspect"
                if a.new_project.is_none() && a.services.is_empty() && a.projects.is_empty() =>
            {
                ()
            }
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
        self.run(input, None)
    }
    fn run(&mut self, input: Value, receipt: Option<String>) -> Outcome<Value> {
        let at = self.live()?;
        if input == "workspace" {
            let scan = self.snapshot()?;
            let until = if !scan.fixture && scan.items.iter().any(|i| i.current) {
                self.until.min(scan.observed + TTL)
            } else {
                self.until
            };
            let mut view = json!({"at":at,"focus":1,"demo":false,"published":true,"until":until,"discovery":scan});
            if self.live_node.is_some() {
                view["discovery"]["live"] = json!(true);
            }
            return Ok(view);
        }
        if let Some(args) = input.get("service") {
            let mut a: ActionRequest = serde_json::from_value(args.clone())?;
            let state = self.check(&a)?;
            if a.new_project.is_some() {
                a.projects.push(1000 + state.projects.len() as Id);
            }

            let is_read = a.op == "inspect";
            if is_read && !input.get("report").is_some_and(Value::is_object) {
                return Ok(json!({"collect":true}));
            }
            let sequence = if is_read && self.live_node.is_some() {
                let observed = input["report"]["observed"].as_i64().ok_or(Fault::Denied)?;
                if observed == state.observed {
                    if !state.same_report(serde_json::from_value(input["report"].clone())?) {
                        return Err(Fault::Conflict);
                    }
                    return Ok(json!({"message":"已核对最新摘要，设备尚未发布下一份。"}));
                }
                Some(observed)
            } else {
                None
            };
            let task = receipt.map_or_else(token, Ok)?;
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
                    source: if sequence.is_some() {
                        format!("registry/{}", self.profile)
                    } else {
                        format!("{subject}/{task}")
                    },
                    // Review the receipt at intake. The device sampling
                    // time remains in its manifest, sequence and freshness check.
                    observed: c.now,
                    until: self.until,
                };
                let accepted = match sequence {
                    Some(seq) => self.kernel.observe_versioned(&obs, now(), seq),
                    None => self.kernel.observe(&obs, now()),
                };
                if accepted.is_ok() {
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
