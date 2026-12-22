//! Browser owner interface. Independent of MCP agent grants. No path,
//! editable grant, raw observation or caller-selected identity in a request.
use super::*;
use std::path::PathBuf;
pub struct Page {
    pub dir: PathBuf,
    pub key: String,
    pub assistant: Option<assistant::Local>,
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Board,
    Detail {
        task: String,
    },
    Run {
        at: Stamp,
        copy: Option<Id>,
        generation: Option<u64>,
    },
    Inspect {
        at: Stamp,
    },
    Assign {
        at: Stamp,
        personal: bool,
    },
    Review {
        task: String,
    },
}
pub fn detail(k: &Kernel, dir: &Path, task: &str) -> Outcome<Value> {
    let c = Context {
        subject: "reviewer",
        task,
        now: now(),
    };
    let entry = k.task_entry(&c)?;
    let log = k.journal(&c)?;
    let mut verified = vec![];
    for a in &log.actions {
        if let Event::Tool { name, result } = &a.event
            && name == "dispatch"
            && let Some(request) = result["request"].as_str()
            && let Ok(sample) = target::recorded(dir, request)
            && sample.task == entry.task
            && sample.actor == entry.actor
            && sample.request == request
            && result["copy"] == sample.registration.replica
            && result["mode"] == sample.role
            && result
                .get("generation")
                .is_none_or(|v| v == sample.registration.generation)
            && result.get("policy").is_none_or(|v| v == sample.policy)
        {
            verified.push(sample);
        }
    }
    let note = if entry.review.is_some() {
        k.review_note(&c, &Key::Link(BUILDER))?
    } else {
        None
    };
    let mut result = json!({"entry":entry,"log":log,"verified":verified,"review_note":note});
    if let Some(concepts) = result["entry"]["review"]["knowledge"]["concepts"].as_object() {
        let mut notes = serde_json::Map::new();
        for key in concepts.keys() {
            let concept = key.parse().map_err(|_| Fault::Conflict)?;
            if let Some(note) = k.review_note(&c, &Key::Object(concept))? {
                notes.insert(key.clone(), json!(note));
            }
        }
        if !notes.is_empty() {
            result["concept_notes"] = Value::Object(notes);
        }
    }
    Ok(result)
}
impl Page {
    pub fn workspace_status(&self, v: &mut Value) -> Outcome<()> {
        let c = catalog(&db(&self.dir)?)?;
        v["relay_builds"] = json!(c.relay_builds);
        v["local_checkout"] = json!(c.local());
        Ok(())
    }
    pub fn authorize(&self) -> Outcome<Grant> {
        let g = authenticate(&db(&self.dir)?, &self.key, now())?;
        if g.scope != Scope::Page {
            return Err(Fault::Denied);
        }
        Ok(g)
    }
    pub fn handle(&self, k: &mut Kernel, data: Value) -> Outcome<Value> {
        let action: Action = serde_json::from_value(data)?;
        let g = self.authorize()?;
        let current = catalog(&db(&self.dir)?)?;
        let expected = match &action {
            Action::Board => {
                let recent = k.recent_tasks(&ctx("reviewer", "index", now()), 30)?;
                let rows: Vec<_> = recent
                    .iter()
                    .map(|r| {
                        json!({"task":r.task,"actor":r.actor,"state":r.state,
                    "started":r.started,"last_tool":r.last_tool,"reviewed":r.review.is_some()})
                    })
                    .collect();
                let copies: Vec<_> = current
                    .slots
                    .iter()
                    .map(|s| {
                        json!({"id":s.registration.replica,
                    "name":s.name,"release":current.release==Some(s.registration.replica),
                    "generation":s.registration.generation,"readable":g.includes(&s.registration)})
                    })
                    .collect();
                let at = k.stamp(&ctx("editor", "focus", now()))?;
                let viewer = ctx("viewer", "board", now());
                let stamp = k.stamp(&viewer)?;
                let mut summary = None;
                let mut personal = None;
                if current.local() {
                    let details = k.query(
                        &viewer,
                        Query::Details {
                            object: Reference {
                                at: stamp,
                                id: PROJECT,
                            },
                            wiki: true,
                        },
                    )?;
                    summary = details.facts.into_iter().find_map(|d| match d.fact {
                        Fact::Wiki {
                            object: PROJECT,
                            text,
                        } => Some(text),
                        _ => None,
                    });
                } else {
                    let assigned = k.query(
                        &viewer,
                        Query::Owner {
                            object: Reference {
                                at: stamp,
                                id: HOST,
                            },
                        },
                    )?;
                    personal = Some(assigned.decision == Some(Decision::Owner(OWNER)));
                }
                return Ok(
                    json!({"at":at,"tasks":rows,"copies":copies,"project":current.project,"host":current.host,
                     "assistant":self.assistant.as_ref().map(|a|&a.model),
                     "local_checkout":current.local(),"dependency":current.dependency,"personal":personal,"summary":summary,
                     "until":g.until,"projectId":PROJECT,"deviceId":HOST,"databaseId":current.dependency.as_ref().map(|_| DATABASE),"relay":current.relay}),
                );
            }
            Action::Detail { task } => return detail(k, &self.dir, task),
            Action::Review { task } => {
                review(k, &self.dir, task)?;
                return detail(k, &self.dir, task);
            }
            Action::Assign { .. } | Action::Run { copy: None, .. } if current.local() => {
                return Err(Fault::Denied);
            }
            Action::Run { at, .. } | Action::Inspect { at } | Action::Assign { at, .. } => at,
        };
        if *expected != k.stamp(&ctx("editor", "focus", now()))? {
            return Err(Fault::Stale);
        }
        let mut s = Session::start(k, &self.dir, &self.key)?;
        let result = (|| -> Outcome<Value> {
            s.call(k, "overview", json!({}))?;
            let project = s.object(PROJECT)?;
            match action {
                Action::Run {
                    copy, generation, ..
                } => {
                    let (proof, destination) = if s.seen.local() {
                        (Value::Null, None)
                    } else {
                        let destination = s.object(DATABASE)?;
                        let proof = s.call(
                            k,
                            "dependency_route",
                            json!({"from":project,"to":destination}),
                        )?;
                        (proof, Some(destination))
                    };
                    let id = copy.or(s.seen.release).ok_or(Fault::Denied)?;
                    if generation != Some(s.seen.slot(id)?.registration.generation) {
                        return Err(Fault::Stale);
                    }
                    let version = if let Some(id) = copy {
                        s.call(
                            k,
                            "explore",
                            json!({"object":project,"direction":"outgoing","kind":"has_copy"}),
                        )?;
                        while !s.objects.contains_key(&id) && !s.cursor.is_empty() {
                            let cursor = s.cursor.first().unwrap().clone();
                            s.call(k, "resume", json!({"cursor":cursor}))?;
                        }
                        s.call(
                            k,
                            "read_copy",
                            json!({"copy":s.object(id)?,"dependency":destination}),
                        )?
                    } else {
                        s.call(
                            k,
                            "read_release",
                            json!({"project":project,"dependency":destination}),
                        )?
                    };
                    Ok(json!({"proof":proof,"version":version}))
                }
                Action::Inspect { .. } => s.call(k, "inspect_registry", json!({"project":project})),
                Action::Assign { personal, .. } => {
                    if personal {
                        s.call(k, "assign_self", json!({"device":s.object(HOST)?}))
                    } else {
                        let answer = s.set_owner(k, TEAM)?;
                        k.trace_tool(&s.context(), "assign_team", answer.clone())?;
                        Ok(answer)
                    }
                }
                _ => Err(Fault::Denied),
            }
        })();
        let state = if result.is_ok() {
            TaskState::Completed
        } else {
            TaskState::Incomplete
        };
        let status = s.end(k, state)?;
        Ok(json!({"status":status,"result":result.unwrap_or_else(|e|json!({"error":code(&e)}))}))
    }
}
