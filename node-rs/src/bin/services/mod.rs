use clusterpilot_node::{
    cognition::*,
    support::{nonce, valid_id},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

mod catalog;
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
    cached: Option<(Stamp, Rc<Snapshot>)>,
    live_node: Option<String>,
    checks: rusqlite::Connection,
}
impl Workspace {
    fn live(&self) -> Outcome<Stamp> {
        if now() >= self.until {
            return Err(Fault::Denied);
        }
        self.kernel.stamp(&ctx("viewer", "view"))
    }
    fn snapshot(&mut self) -> Outcome<Rc<Snapshot>> {
        let at = self.live()?;
        if let Some((cached, value)) = &self.cached
            && *cached == at
        {
            return Ok(value.clone());
        }
        let mut value = Snapshot::restore(
            &mut self.kernel,
            &self.checks,
            self.device,
            self.live_node.is_some(),
            self.profile == "sample",
        )?;
        if let Some(origin) = &value.request {
            let db = &self.checks;
            use rusqlite::OptionalExtension;
            let check: Option<(i64, String)> = db
                .query_row(
                    "SELECT observed, request FROM service_check WHERE anchor=?1 AND observed>=?2",
                    rusqlite::params![origin, value.observed],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if let Some((observed, request)) = check {
                value.observed = observed;
                value.last_request = Some(request);
                value.added.clear();
            }
        }
        if self.live()? != at {
            return Err(Fault::Stale);
        }
        let value = Rc::new(value);
        self.cached = Some((at, value.clone()));
        Ok(value)
    }
    fn check(&mut self, a: &ActionRequest) -> Outcome<Rc<Snapshot>> {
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
                if a.new_project.is_none() && a.services.is_empty() && a.projects.is_empty() => {}
            "assign" | "skip" => {
                let state = state.at_time(now());
                state.validate(a)?;
                return Ok(state);
            }
            _ => return Err(Fault::Denied),
        }
        Ok(state)
    }
    fn read(&mut self, input: Value, actor: &str) -> Outcome<Value> {
        if let Some(body) = input.get("catalog") {
            if input.as_object().is_none_or(|v| v.len() != 1) {
                return Err(Fault::Denied);
            }
            return self.lookup(catalog::Lookup::parse(body)?, actor);
        }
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
        self.run(input, None, false, None)
    }
    fn start_action(&self, grant: &str, op: &str, device: Id) -> Outcome<()> {
        if self.checks.execute(
            "UPDATE assistant_action SET started=?1 WHERE grant_id=?2 AND op=?3 AND started IS NULL
             AND EXISTS(SELECT 1 FROM assistant_grant WHERE id=?2 AND expires>?1 AND device=?4)",
            rusqlite::params![now(), grant, op, device],
        )? != 1 {
            return Err(Fault::Denied);
        }
        Ok(())
    }
    fn run(
        &mut self,
        input: Value,
        receipt: Option<String>,
        initial_archive: bool,
        delegation: Option<&str>,
    ) -> Outcome<Value> {
        let at = self.live()?;
        if input == "workspace" {
            let scan = self.snapshot()?.at_time(now());
            let until = if self.live_node.is_none()
                && !scan.fixture
                && scan.items.iter().any(|i| i.current)
            {
                self.until.min(scan.observed + TTL)
            } else {
                self.until
            };
            let mut view = json!({"at":at,"focus":1,"demo":false,"published":true,"until":until,"discovery":*scan});
            if self.live_node.is_some() {
                view["discovery"]["live"] = json!(true);
                // Current refers to the latest inventory, not a liveness proof.
                view["discovery"]["status_at"] = json!(scan.observed);
            }
            return Ok(view);
        }
        if let Some(args) = input.get("service") {
            let mut a: ActionRequest = serde_json::from_value(args.clone())?;
            let state = self.check(&a)?;
            if let Some(grant) = delegation {
                if a.op != "assign" {
                    return Err(Fault::Denied);
                }
                self.start_action(grant, "assign_project", a.device)?;
                if matches!(self.kernel.stamp(&ctx("assistant", grant)), Err(Fault::Denied)) {
                    let mut writer = policy("assistant", true, false);
                    writer.confirm = false;
                    self.kernel.install(&writer)?;
                }
            }
            if a.new_project.is_some() {
                a.projects.push(1000 + state.projects.len() as Id);
            }

            let is_read = a.op == "inspect";
            if is_read && !input.get("report").is_some_and(Value::is_object) {
                return Ok(json!({"collect":true}));
            }
            let task = receipt.map_or_else(token, Ok)?;
            let mut identical = false;
            let sequence = if is_read {
                let observed = input["report"]["observed"].as_i64().ok_or(Fault::Denied)?;
                if observed < state.observed
                    || self.live_node.is_none() && observed == state.observed
                {
                    return Err(Fault::Stale);
                }
                identical = self.live_node.is_some()
                    && state.same_report(serde_json::from_value(input["report"].clone())?);
                if observed == state.observed {
                    if !identical {
                        return Err(Fault::Conflict);
                    }
                    if state.last_request.as_ref().or(state.request.as_ref()) == Some(&task) {
                        return Ok(
                            json!({"message":"已核对最新摘要。","task":task,"changed":false,
                            "observed":observed,"complete":state.complete(),"checked":0,"verified":0}),
                        );
                    }
                }
                Some(observed)
            } else {
                None
            };
            let subject = if is_read {
                "registry"
            } else if delegation.is_some() {
                "assistant"
            } else {
                "owner"
            };
            let c = ctx(subject, &task);
            self.kernel.begin_task(&c)?;
            if identical {
                let observed = sequence.ok_or(Fault::Denied)?;
                let result = (|| -> Outcome<()> {
                    self.kernel.trace_tool(&c,"service_summary",json!({"device":self.device,
                       "source":self.profile,"request":task,"observed":observed,"changed":false,"anchor":state.request}))?;
                    self.checks.execute(
                        "INSERT OR REPLACE INTO service_check(slot,anchor,observed,request) VALUES (?4,?1,?2,?3)",
                        rusqlite::params![state.request,observed,task, if state.shared() {self.device} else {1}])?;
                    self.cached = None;
                    Ok(())
                })();
                self.kernel.end_task(
                    &ctx("review", &task),
                    if result.is_ok() {
                        TaskState::Completed
                    } else {
                        TaskState::Incomplete
                    },
                )?;
                result?;
                let message = if state.complete() {
                    "自检完成，服务没有变化。"
                } else {
                    "部分来源未响应，已返回的服务没有变化。"
                };
                return Ok(
                    json!({"message":message,"task":task,"changed":false,"observed":observed,"complete":state.complete(),"verified":0,"checked":0}),
                );
            }
            let result = if is_read {
                let report = serde_json::from_value::<Report>(input["report"].clone());
                report.map_err(Fault::from).and_then(|report| {
                    state.ingest(&mut self.kernel, &c, &self.profile, report, initial_archive)
                })
            } else {
                state.answer(&mut self.kernel, &c, &a, delegation)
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
            // A delegated change is not independent owner evidence for itself.
            for record in source.into_iter().filter(|_| delegation.is_none()) {
                let key = record.key();
                let obs = Observation {
                    record,
                    source: if sequence.is_some() {
                        format!("registry/{}", self.profile)
                    } else {
                        "owner".into()
                    },
                    // Review the receipt at intake. The device sampling
                    // time remains in its manifest, sequence and freshness check.
                    observed: c.now,
                    until: self.until,
                };
                // Two receipts can arrive in the same second. Order reports by
                // source time and authenticated choices by their committed revision.
                let order = sequence.unwrap_or(a.at.revision + 1);
                if matches!(self.kernel.observe_versioned(&obs, now(), order), Ok(true)) {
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
            let mut result =
                json!({"message":message,"task":task,"verified":verified,"checked":count});
            if let Some(observed) = sequence {
                result["changed"] = json!(true);
                result["observed"] = json!(observed);
                result["complete"] = json!(
                    input["report"]["coverage"]
                        .as_array()
                        .is_some_and(|rows| rows.iter().all(|r| r["ok"] == true))
                );
            }
            return Ok(result);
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
