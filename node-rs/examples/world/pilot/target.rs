//! A real, isolated revision service on a private pipe. The process owns its
//! registry and checks the capability again. The caller cannot supply a path,
//! a grant, an authorization clock or a revision. No Git commands are run.
use super::*;
use clusterpilot_node::access::{Action as Permit, Principal, Rule};
use clusterpilot_node::support::{nonce, valid_id};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use std::process::{Command, Stdio};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    key: String,
    request: String,
    task: String,
    actor: String,
    policy: i64,
    expected: Registration,
    fixed: Option<Id>,
    exclude_release: bool,
    release_version: Option<i64>,
    builder_version: Option<i64>,
    until: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub request: String,
    pub task: String,
    pub actor: String,
    pub policy: i64,
    pub observed: i64,
    pub role: String,
    pub registration: Registration,
    pub branch: Option<String>,
    pub commit: String,
}

fn principal(g: &Grant) -> Principal<'_> {
    Principal {
        source: "local-hub",
        agent: &g.actor,
    }
}
fn rule(g: &Grant) -> Rule<'_> {
    Rule {
        principal: principal(g),
        node: "local-target",
        version: g.version as u64,
        expires: Some(g.until),
    }
}
fn role(fixed: Option<Id>) -> String {
    if fixed.is_none() {
        "release"
    } else {
        "selected"
    }
    .into()
}
fn validate(ticket: &Ticket, sample: &Sample, now: i64) -> Outcome<()> {
    if sample.request != ticket.request
        || sample.task != ticket.task
        || sample.actor != ticket.actor
        || sample.policy != ticket.policy
        || sample.registration != ticket.expected
        || sample.role != role(ticket.fixed)
        || sample.observed > now
        || now >= ticket.until
        || !(valid_hex(&sample.commit, 40) || valid_hex(&sample.commit, 64))
    {
        return Err(Fault::Stale);
    }
    Ok(())
}
pub fn recorded(dir: &Path, id: &str) -> Outcome<Sample> {
    recorded_in(&db(dir)?, id)
}
pub(super) fn recorded_in(db: &rusqlite::Connection, id: &str) -> Outcome<Sample> {
    let raw: String = db
        .query_row("SELECT body FROM receipts WHERE request=?", [id], |r| {
            r.get(0)
        })
        .optional()?
        .ok_or(Fault::Denied)?;
    Ok(serde_json::from_str(&raw)?)
}
fn serve(dir: &Path, ticket: Ticket) -> Outcome<Sample> {
    if !valid_id(&ticket.request) || !valid_id(&ticket.task) {
        return Err(Fault::Invalid("request"));
    }
    let mut db = db(dir)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let time = now();
    let g = authenticate(&tx, &ticket.key, time)?;
    if ticket.actor != g.actor || ticket.policy != g.version || !g.permits(ticket.fixed) {
        return Err(Fault::Denied);
    }
    let c = catalog(&tx)?;
    if (ticket.exclude_release && (ticket.fixed.is_none() || ticket.fixed == c.release))
        || ticket.release_version
            != (ticket.fixed.is_none() || ticket.exclude_release).then_some(c.release_version)
    {
        return Err(Fault::Stale);
    }
    if ticket
        .builder_version
        .is_some_and(|v| v != c.builder_version)
    {
        return Err(Fault::Stale);
    }
    let slot = c.target(ticket.fixed)?;
    let id = slot.registration.replica;
    let r = &slot.registration;
    if r != &ticket.expected || g.generation != r.generation || time >= r.until.min(ticket.until) {
        return Err(Fault::Stale);
    }
    if !rule(&g).admits(
        principal(&g),
        &r.node,
        Permit::Revision(&r.service_key),
        time,
        1,
        |a| matches!(a,Permit::Revision(key) if g.granted.iter().any(|s|s==key)),
    ) {
        return Err(Fault::Denied);
    }
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM receipts WHERE request=?)",
        [&ticket.request],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Fault::Conflict);
    }
    let path = checkout(&tx, id)?;
    let revision = projects::sample(&path).map_err(Fault::Invalid)?;
    if checkout(&tx, id)? != path {
        return Err(Fault::Stale);
    }
    let observed = now();
    if observed < time || observed >= g.until.min(r.until) {
        return Err(Fault::Stale);
    }
    let sample = Sample {
        request: ticket.request.clone(),
        task: ticket.task.clone(),
        actor: g.actor,
        policy: g.version,
        observed,
        role: role(ticket.fixed),
        registration: r.clone(),
        branch: revision.branch,
        commit: revision.commit,
    };
    validate(&ticket, &sample, observed)?;
    tx.execute(
        "INSERT INTO receipts VALUES(?,?,?)",
        params![
            sample.request,
            sample.actor,
            serde_json::to_string(&sample)?
        ],
    )?;
    tx.commit()?;
    Ok(sample)
}

pub fn receive(dir: &Path) -> Value {
    let input = io::stdin().lock().take(8192);
    let result = serde_json::from_reader(input)
        .map_err(Fault::Encoding)
        .and_then(|t| serve(dir, t));
    match result {
        Ok(sample) => json!({"sample":sample}),
        Err(e) => json!({"error":code(&e)}),
    }
}

fn send(dir: &Path, ticket: &Ticket) -> Outcome<Sample> {
    let offline = || Fault::Invalid("target_unavailable");
    let mut child = Command::new(std::env::current_exe().map_err(|_| offline())?)
        .env_clear()
        .arg("pilot")
        .arg("target")
        .arg(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| offline())?;
    let sent = child
        .stdin
        .take()
        .ok_or_else(offline)?
        .write_all(&serde_json::to_vec(ticket)?);
    let reply = child.wait_with_output().map_err(|_| offline())?;
    if sent.is_err() || !reply.status.success() || reply.stdout.len() > 8192 {
        return Err(offline());
    }
    let response: Value = serde_json::from_slice(&reply.stdout)?;
    if let Some(err) = response["error"].as_str() {
        return Err(match err {
            "denied" => Fault::Denied,
            "stale" => Fault::Stale,
            "project_unsupported" => Fault::Invalid("project_unsupported"),
            "project_access_denied" => Fault::Invalid("project_access_denied"),
            "project_changing" => Fault::Invalid("project_changing"),
            "project_unavailable" => Fault::Invalid("project_unavailable"),
            _ => offline(),
        });
    }
    let sample: Sample = serde_json::from_value(response["sample"].clone())?;
    validate(ticket, &sample, now())?;
    if recorded(dir, &sample.request)? != sample {
        return Err(Fault::Conflict);
    }
    Ok(sample)
}

impl Session {
    pub fn read_version(
        &mut self,
        k: &mut Kernel,
        fixed: Option<Id>,
        exclude_release: bool,
    ) -> Outcome<Sample> {
        if !self.grant.permits(fixed) {
            return Err(Fault::Denied);
        }
        if self.attempted {
            return Err(Fault::Invalid("read_already_attempted"));
        }
        if !self.unknown_checks.is_empty() {
            return Err(Fault::Invalid("unknown_condition"));
        }
        let db = db(&self.dir)?;
        let current = catalog(&db)?;
        if exclude_release && (fixed.is_none() || current.release == fixed) {
            return Err(Fault::Denied);
        }
        if self
            .checked_builder
            .is_some_and(|v| v != current.builder_version)
        {
            return Err(Fault::Stale);
        }
        let slot = current.target(fixed)?;
        let r = &slot.registration;
        if self
            .checked_release
            .is_some_and(|expected| Some(expected) != current.release_at())
            || self.seen.slot(r.replica)?.registration != *r
            || self.grant.generation != r.generation
        {
            return Err(Fault::Stale);
        }
        let grant = authenticate(&db, &self.key, now())?;
        if grant != self.grant {
            return Err(Fault::Denied);
        }
        let reference = Reference {
            at: self.stamp.clone(),
            id: r.replica,
        };
        let selected = k.select(&self.context(), &reference, r)?;
        k.recheck_read(
            &self.context(),
            &selected,
            r,
            ReadCheck {
                principal: principal(&grant),
                rule: rule(&grant),
                floor: 1,
                granted: &grant.granted,
            },
        )?;
        let request = nonce().map_err(|_| Fault::Invalid("request"))?;
        let ticket = Ticket {
            key: self.key.clone(),
            task: self.id.clone(),
            actor: grant.actor.clone(),
            policy: grant.version,
            expected: r.clone(),
            fixed,
            exclude_release,
            release_version: (fixed.is_none() || exclude_release)
                .then_some(current.release_version),
            builder_version: self.checked_builder,
            request: request.clone(),
            until: selected.until.min(grant.until),
        };
        // Persist the intent before sending, even if the pipe later breaks.
        k.trace_tool(
            &self.context(),
            "dispatch",
            json!({"request":request,"copy":r.replica,"mode":role(fixed),
                "policy":grant.version,"generation":r.generation,
                "use_scope":guidance::use_scope(r, ticket.release_version, exclude_release)?,
                "exclude_release":exclude_release,
                "registry_check":self.registry_check,
                "release_version":ticket.release_version,
                "builder_version":self.checked_builder,
                "checked_owner":self.fact_checks.contains_key(&MAINTAINER),
                "fact_checks":self.fact_checks.values().collect::<Vec<_>>()}),
        )?;
        self.attempted = true;
        let sample = send(&self.dir, &ticket)?;
        self.check(k)?;
        let current = catalog(&db)?;
        if current.target(fixed)?.registration != sample.registration
            || ticket.release_version
                != (fixed.is_none() || exclude_release).then_some(current.release_version)
            || self
                .checked_builder
                .is_some_and(|v| v != current.builder_version)
        {
            return Err(Fault::Stale);
        }
        k.recheck_read(
            &self.context(),
            &selected,
            &sample.registration,
            ReadCheck {
                principal: principal(&grant),
                rule: rule(&grant),
                floor: 1,
                granted: &grant.granted,
            },
        )?;
        k.receipt(
            &self.context(),
            Receipt {
                request,
                initiator: ORIGIN,
                relay: None,
                executor: HOST,
                observed: sample.observed,
                inspected: slot.facts().into_iter().map(|f| f.key()).collect(),
            },
        )?;
        self.sample = Some(sample.clone());
        Ok(sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn setup() -> (tempfile::TempDir, PathBuf, Ticket) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let dir = root.join("workspace");
        let copies = ["one", "two"]
            .into_iter()
            .map(|name| {
                let path = root.join(name);
                fs::create_dir_all(path.join(".git")).unwrap();
                fs::write(path.join(".git/HEAD"), "a".repeat(40)).unwrap();
                Checkout {
                    name: name.into(),
                    path,
                    release: name == "one",
                }
            })
            .collect();
        init(
            &dir,
            Manifest {
                project: "project".into(),
                dependency: "db".into(),
                host: "host".into(),
                relay: "relay".into(),
                relay_builds: None,
                copies,
            },
        )
        .unwrap();
        let mut k = Kernel::open(dir.join("graph.sqlite")).unwrap();
        let (g, key) = issue(&dir, &mut k, "agent-reader", Scope::Release, 600, None).unwrap();
        let expected = catalog(&db(&dir).unwrap()).unwrap().slots[0]
            .registration
            .clone();
        let ticket = Ticket {
            key,
            request: nonce().unwrap(),
            task: nonce().unwrap(),
            actor: g.actor,
            policy: g.version,
            expected,
            fixed: None,
            exclude_release: false,
            release_version: Some(1),
            builder_version: None,
            until: g.until,
        };
        (tmp, dir, ticket)
    }

    #[test]
    fn pinned_exclusion_is_also_enforced_inside_target() {
        let (_tmp, dir, mut ticket) = setup();
        let mut k = Kernel::open(dir.join("graph.sqlite")).unwrap();
        let (g, key) = issue(
            &dir,
            &mut k,
            "agent-pinned",
            Scope::Copy(FIRST_COPY),
            600,
            None,
        )
        .unwrap();
        ticket.actor = g.actor;
        ticket.policy = g.version;
        ticket.key = key;
        ticket.fixed = Some(FIRST_COPY);
        ticket.exclude_release = true;
        assert!(matches!(serve(&dir, ticket.clone()), Err(Fault::Stale)));
        let switched = change(&dir, Change::Switch(FIRST_COPY + 1)).unwrap();
        ticket.release_version = Some(switched.release_version);
        // No-op assignment must not invalidate a safe pending operation.
        change(&dir, Change::Switch(FIRST_COPY + 1)).unwrap();
        assert_eq!(
            serve(&dir, ticket).unwrap().registration.replica,
            FIRST_COPY
        );
    }

    #[test]
    fn old_catalog_does_not_invent_past_switches() {
        let (_tmp, dir, _) = setup();
        let mut c = json!(catalog(&db(&dir).unwrap()).unwrap());
        c.as_object_mut().unwrap().remove("release_version");
        let restored: Catalog = serde_json::from_value(c).unwrap();
        assert_eq!(restored.release_at(), Some((FIRST_COPY, 1)));
    }

    #[test]
    fn fact_receipts_distinguish_absence_and_retraction() {
        let (_tmp, dir, ticket) = setup();
        let mut k = Kernel::open(dir.join("graph.sqlite")).unwrap();
        let mut s = Session::start(&k, &dir, &ticket.key).unwrap();
        s.call(&mut k, "overview", json!({})).unwrap();
        let project = s.object(PROJECT).unwrap();
        let device = s.object(RELAY).unwrap();
        let args = json!({"device":device,"project":project,"topic":"builder"});
        assert!(
            s.call(
                &mut k,
                "verify_fact",
                json!({"device":device,"project":project,"topic":"owner"})
            )
            .is_err()
        );
        let first = s.call(&mut k, "verify_fact", args.clone()).unwrap();
        assert!(first["value"].is_null());
        assert_eq!(first["known"], false);
        assert!(matches!(
            s.read_version(&mut k, None, false),
            Err(Fault::Invalid("unknown_condition"))
        ));
        assert!(!s.attempted);
        assert_eq!(first["version"], 1);
        change(&dir, Change::Builder(Some(false))).unwrap();
        change(&dir, Change::Builder(Some(false))).unwrap();
        let second = s.call(&mut k, "verify_fact", args.clone()).unwrap();
        assert_eq!(second["known"], true);
        assert_eq!(second["value"], false);
        assert_eq!(second["version"], 2);
        assert_eq!(second["fact_check"], s.fact_checks[&BUILDER]);
        assert_ne!(first["fact_check"], second["fact_check"]);
        assert!(matches!(
            k.recent_relation_checks(&s.context(), BUILDER, 1),
            Err(Fault::Denied)
        ));
        let auditor = ctx("reviewer", "index", now());
        assert!(matches!(
            k.reviewed_dispatches(&s.context(), "selection"),
            Err(Fault::Denied)
        ));
        assert!(
            k.reviewed_dispatches(&auditor, "selection")
                .unwrap()
                .is_empty()
        );
        let checks = k.recent_relation_checks(&auditor, BUILDER, 8).unwrap();
        assert_eq!(checks.len(), 2);
        assert_eq!(checks[0].0, s.id);
        assert_eq!(second["fact_check"], checks[0].1.request);
        assert_eq!(first["fact_check"], checks[1].1.request);
        assert!(
            k.recent_relation_checks(&auditor, MAINTAINER, 8)
                .unwrap()
                .is_empty()
        );
        assert!(k.recent_relation_checks(&auditor, BUILDER, 0).is_err());
        assert_eq!(
            k.recent_relation_checks(&auditor, BUILDER, 1)
                .unwrap()
                .len(),
            1
        );
        s.end(&mut k, TaskState::Completed).unwrap();
        let mut next = Session::start(&k, &dir, &ticket.key).unwrap();
        next.call(&mut k, "overview", json!({})).unwrap();
        assert!(next.call(&mut k, "verify_fact", args).is_err());
        next.end(&mut k, TaskState::Incomplete).unwrap();
    }

    #[test]
    fn conditional_read_pins_inspected_release_and_rechecks_builder_version() {
        let (_tmp, dir, mut ticket) = setup();
        let mut k = Kernel::open(dir.join("graph.sqlite")).unwrap();
        let mut s = Session::start(&k, &dir, &ticket.key).unwrap();
        s.call(&mut k, "overview", json!({})).unwrap();
        let project = s.object(PROJECT).unwrap();
        let request = json!({"device":s.object(HOST).unwrap(),"project":project,"topic":"owner"});
        s.call(&mut k, "inspect_registry", json!({"project":project}))
            .unwrap();
        change(&dir, Change::Switch(FIRST_COPY + 1)).unwrap();
        assert!(matches!(
            s.call(&mut k, "verify_fact", request.clone()),
            Err(Fault::Stale)
        ));
        change(&dir, Change::Switch(FIRST_COPY)).unwrap();
        // The original name is back, but this is a different role assignment.
        assert!(matches!(
            s.call(&mut k, "verify_fact", request.clone()),
            Err(Fault::Stale)
        ));
        s.call(&mut k, "inspect_registry", json!({"project":project}))
            .unwrap();
        let owner = s.call(&mut k, "verify_fact", request).unwrap();
        assert_eq!(owner["value"], "运维团队");
        change(&dir, Change::Switch(FIRST_COPY + 1)).unwrap();
        assert!(matches!(
            s.read_version(&mut k, None, false),
            Err(Fault::Stale)
        ));
        change(&dir, Change::Switch(FIRST_COPY)).unwrap();
        assert!(matches!(
            s.read_version(&mut k, None, false),
            Err(Fault::Stale)
        ));
        assert!(matches!(serve(&dir, ticket.clone()), Err(Fault::Stale)));
        s.end(&mut k, TaskState::Incomplete).unwrap();
        let mut s = Session::start(&k, &dir, &ticket.key).unwrap();
        s.call(&mut k, "overview", json!({})).unwrap();
        let project = s.object(PROJECT).unwrap();
        change(&dir, Change::Builder(Some(true))).unwrap();
        let query = json!({"project":project,"device":s.object(RELAY).unwrap(),"topic":"builder"});
        let result = s.call(&mut k, "verify_fact", query).unwrap();
        assert_eq!(result["value"], true);
        ticket.builder_version = s.checked_builder;
        ticket.release_version = Some(catalog(&db(&dir).unwrap()).unwrap().release_version);
        change(&dir, Change::Builder(Some(false))).unwrap();
        change(&dir, Change::Builder(Some(true))).unwrap();
        assert!(matches!(
            s.read_version(&mut k, None, false),
            Err(Fault::Stale)
        ));
        assert!(!s.attempted);
        assert!(matches!(serve(&dir, ticket.clone()), Err(Fault::Stale)));
        assert!(recorded(&dir, &ticket.request).is_err());
        s.end(&mut k, TaskState::Incomplete).unwrap();
    }

    #[test]
    fn local_registration_has_no_demo_facts_or_release_authority() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let repo = base.join("real-project");
        fs::create_dir_all(repo.join(".git")).unwrap();
        let dir = base.join("workspace");
        // HEAD need not exist until the first read.
        local(&dir, &repo).unwrap();
        local(&dir, &repo).unwrap();
        let db = db(&dir).unwrap();
        let c = catalog(&db).unwrap();
        assert_eq!(c.project, "real-project");
        assert_eq!(c.slots.len(), 1);
        assert!(c.local() && c.relay.is_none() && c.dependency.is_none());
        assert!(c.target(None).is_err());
        assert!(change(&dir, Change::Switch(FIRST_COPY)).is_err());
        assert!(change(&dir, Change::Builder(Some(true))).is_err());
        let mut k = Kernel::open(dir.join("graph.sqlite")).unwrap();
        for scope in [
            Scope::Maintain,
            Scope::Builder,
            Scope::Release,
            Scope::RecallRelease,
            Scope::Copy(FIRST_COPY + 1),
        ] {
            assert!(matches!(
                issue(&dir, &mut k, "agent-unavailable", scope, 60, None),
                Err(Fault::Denied)
            ));
        }
        let (_, key) = issue(
            &dir,
            &mut k,
            "agent-project",
            Scope::RecallCopy(FIRST_COPY),
            60,
            None,
        )
        .unwrap();
        let mut s = Session::start(&k, &dir, &key).unwrap();
        let overview = s.call(&mut k, "overview", json!({})).unwrap();
        assert_eq!(overview["objects"].as_array().unwrap().len(), 4);
        for term in ["运维团队", "版本库", "中继"] {
            let hits = s.call(&mut k, "search", json!({"term":term})).unwrap();
            assert!(hits["objects"].as_array().unwrap().is_empty());
        }
        let project = s.object(PROJECT).unwrap();
        assert!(matches!(
            s.call(&mut k, "read_release", json!({"project":project})),
            Err(Fault::Denied)
        ));
        assert!(!s.attempted);
        s.end(&mut k, TaskState::Incomplete).unwrap();
        let (_, page_key) = issue(&dir, &mut k, "agent-page", Scope::Page, 120, None).unwrap();
        let page = page::Page {
            dir: dir.clone(),
            key: page_key,
            assistant: None,
        };
        let board = page.handle(&mut k, json!({"action":"board"})).unwrap();
        assert_eq!(board["local_checkout"], true);
        assert!(board["personal"].is_null());
        for body in [
            json!({"action":"assign","personal":true,"at":board["at"]}),
            json!({"action":"run","at":board["at"],"generation":1}),
        ] {
            assert!(matches!(page.handle(&mut k, body), Err(Fault::Denied)));
        }
        let other = base.join("other");
        fs::rename(&repo, &other).unwrap();
        assert!(local(&dir, &other).is_err());
        fs::create_dir_all(repo.join(".git")).unwrap();
        assert!(local(&dir, &repo).is_err());
        assert!(matches!(checkout(&db, FIRST_COPY), Err(Fault::Stale)));
    }

    #[test]
    fn page_cannot_issue_or_delegate_knowledge_access() {
        let (_tmp, dir, _) = setup();
        let mut k = Kernel::open(dir.join("graph.sqlite")).unwrap();
        let (parent, _) = issue(&dir, &mut k, "agent-page-owner", Scope::Page, 600, None).unwrap();
        for grant in [
            Scope::Learn,
            Scope::Recall,
            Scope::RecallRelease,
            Scope::RecallCopy(FIRST_COPY),
        ] {
            assert!(issue(&dir, &mut k, "agent-child", grant, 60, Some(&parent)).is_err());
        }
    }

    #[test]
    fn knowledge_sessions_page_through_homonyms_and_keep_one_identity_on_rename() {
        let (_tmp, dir, _) = setup();
        let mut k = Kernel::open(dir.join("graph.sqlite")).unwrap();
        let (_, key) = issue(&dir, &mut k, "agent-artist", Scope::Learn, 600, None).unwrap();
        let mut learn = Session::start(&k, &dir, &key).unwrap();
        for count in [32, 32, 2] {
            let changes: Vec<_> = (0..count)
                .map(|i| {
                    json!({
                        "op":"entity","entity":"物件","id":format!("$item{i}"),"name":"同名"
                    })
                })
                .collect();
            let saved = learn
                .call(
                    &mut k,
                    "write_knowledge",
                    json!({"changes":changes,"evidence":"多个同名物件"}),
                )
                .unwrap();
            assert_eq!(saved["changes"], count);
        }
        let first = learn
            .call(
                &mut k,
                "resolve_name",
                json!({"name":"同名","entity":"物件"}),
            )
            .unwrap();
        assert_eq!(first["truncated"], true);
        assert_eq!(first["objects"].as_array().unwrap().len(), 64);
        let last = learn
            .call(
                &mut k,
                "resolve_name",
                json!({"name":"同名","entity":"物件","after":first["after"]}),
            )
            .unwrap();
        assert_eq!(last["objects"].as_array().unwrap().len(), 2);
        assert_eq!(last["truncated"], false);
        let object = &last["objects"][0]["ref"];
        let revised = learn
            .call(
                &mut k,
                "write_knowledge",
                json!({"changes":[
            {"op":"rename","object":object,"name":"新名字","aliases":["新别名"]},
            {"op":"attribute","object":object,"field":"可借","value":false}
        ],"evidence":"验证实物后纠正"}),
            )
            .unwrap();
        assert!(
            learn
                .call(&mut k, "details", json!({"object":object}))
                .is_err()
        );
        let info = learn
            .call(
                &mut k,
                "details",
                json!({"object":revised["refs"][object.as_str().unwrap()]}),
            )
            .unwrap();
        assert_eq!(info["fields"]["可借"]["value"], false);
        let end = learn
            .call(&mut k, "finish", json!({"outcome":"complete"}))
            .unwrap();
        assert_eq!(end["reviewed"], true);
        drop(k);
        let mut k = Kernel::open(dir.join("graph.sqlite")).unwrap();
        let (_, key) = issue(
            &dir,
            &mut k,
            "agent-reader-knowledge",
            Scope::Recall,
            600,
            None,
        )
        .unwrap();
        let mut reader = Session::start(&k, &dir, &key).unwrap();
        let answer = reader
            .call(&mut k, "search", json!({"term":"新别名"}))
            .unwrap();
        assert_eq!(answer["objects"][0]["name"], "新名字");
        assert_eq!(answer["objects"][0]["source"], "agent");
        let obj = &answer["objects"][0]["ref"];
        assert!(matches!(
            reader.call(
                &mut k,
                "write_knowledge",
                json!({
            "evidence":"只读","changes":[{"op":"rename","object":obj,"name":"改名"}]})
            ),
            Err(Fault::Denied)
        ));
        reader.end(&mut k, TaskState::Completed).unwrap();
    }

    #[test]
    fn reviewed_registration_and_knowledge_changes_keep_their_own_actors() {
        let (_tmp, dir, _) = setup();
        let mut k = Kernel::open(dir.join("graph.sqlite")).unwrap();
        let path = dir.parent().unwrap().join("new");
        fs::create_dir_all(path.join(".git")).unwrap();
        change(
            &dir,
            Change::Add(Checkout {
                name: "third".into(),
                path,
                release: false,
            }),
        )
        .unwrap();
        let (_, key) = issue(&dir, &mut k, "agent-organize", Scope::Learn, 600, None).unwrap();
        let mut learn = Session::start(&k, &dir, &key).unwrap();
        learn.call(&mut k, "overview", json!({})).unwrap();
        let project = learn.object(PROJECT).unwrap();
        learn
            .call(&mut k, "inspect_registry", json!({"project":project}))
            .unwrap();
        learn
            .call(
                &mut k,
                "write_knowledge",
                json!({
            "evidence":"补录资料","changes":[{"op":"note","object":project,"text":"新的材料"}]}),
            )
            .unwrap();
        let finished = learn.end(&mut k, TaskState::Completed).unwrap();
        assert_eq!(finished["reviewed"], true);
        let report = review(&mut k, &dir, &learn.id).unwrap();
        assert_eq!(report.corrected.len(), 3);
        let check = report.knowledge.unwrap();
        assert!(check.paired && check.batches == 1 && check.current == 1);
        let (_, reader) =
            issue(&dir, &mut k, "agent-next", Scope::RecallRelease, 600, None).unwrap();
        let mut s = Session::start(&k, &dir, &reader).unwrap();
        s.call(&mut k, "overview", json!({})).unwrap();
        let project = s.object(PROJECT).unwrap();
        s.call(&mut k, "inspect_registry", json!({"project":project}))
            .unwrap();
        change(&dir, Change::Switch(FIRST_COPY + 1)).unwrap();
        assert!(matches!(
            s.call(&mut k, "read_release", json!({"project":project})),
            Err(Fault::Stale)
        ));
        assert!(!s.attempted);
        s.end(&mut k, TaskState::Incomplete).unwrap();
    }

    #[test]
    fn page_delegation_retains_only_initial_checkouts() {
        let (_tmp, dir, _) = setup();
        let mut k = Kernel::open(dir.join("graph.sqlite")).unwrap();
        let (parent, _) = issue(&dir, &mut k, "agent-page-owner", Scope::Page, 600, None).unwrap();
        let path = dir.parent().unwrap().join("new");
        fs::create_dir_all(path.join(".git")).unwrap();
        let registry = change(
            &dir,
            Change::Add(Checkout {
                name: "third".into(),
                path,
                release: false,
            }),
        )
        .unwrap();
        let (g, _) = issue(
            &dir,
            &mut k,
            "agent-local-test",
            Scope::Release,
            60,
            Some(&parent),
        )
        .unwrap();
        assert_eq!(g.granted, parent.granted);
        assert!(g.includes(&registry.slots[0].registration));
        assert!(!g.includes(&registry.slots[2].registration));
        assert!(matches!(
            issue(
                &dir,
                &mut k,
                "agent-local-other",
                Scope::Copy(FIRST_COPY + 2),
                60,
                Some(&parent)
            ),
            Err(Fault::Denied)
        ));
        revoke(&dir, &mut k, &parent.actor).unwrap();
        assert!(matches!(
            issue(
                &dir,
                &mut k,
                "agent-local-after",
                Scope::View,
                60,
                Some(&parent)
            ),
            Err(Fault::Denied)
        ));
    }

    #[test]
    fn one_request_has_one_immutable_target_receipt() {
        let (_tmp, dir, ticket) = setup();
        let sample = serve(&dir, ticket.clone()).unwrap();
        assert_eq!(sample.commit, "a".repeat(40));
        assert_eq!(sample.branch, None);
        assert!(matches!(serve(&dir, ticket.clone()), Err(Fault::Conflict)));
        assert_eq!(recorded(&dir, &ticket.request).unwrap(), sample);
        let value = serde_json::to_value(&sample).unwrap();
        for (field, other) in [
            ("request", json!("other")),
            ("task", json!("other")),
            ("policy", json!(2)),
            ("actor", json!("other")),
            ("role", json!("selected")),
            ("commit", json!("incomplete")),
            ("observed", json!(sample.observed + 1)),
        ] {
            let mut changed = value.clone();
            changed[field] = other;
            let actual = serde_json::from_value(changed).unwrap();
            assert!(
                matches!(
                    validate(&ticket, &actual, sample.observed),
                    Err(Fault::Stale)
                ),
                "{field}"
            );
        }
        assert!(matches!(
            validate(&ticket, &sample, ticket.until),
            Err(Fault::Stale)
        ));
    }

    #[test]
    fn target_checks_current_role_grant_and_device_before_sampling() {
        let (_tmp, dir, ticket) = setup();
        assert!(matches!(
            serve(
                &dir,
                Ticket {
                    fixed: Some(FIRST_COPY),
                    ..ticket.clone()
                }
            ),
            Err(Fault::Denied)
        ));
        change(&dir, Change::Switch(FIRST_COPY + 1)).unwrap();
        assert!(matches!(serve(&dir, ticket.clone()), Err(Fault::Stale)));
        change(&dir, Change::Switch(FIRST_COPY)).unwrap();
        let updated = change(&dir, Change::Turnover(FIRST_COPY)).unwrap();
        let current = updated.slots[0].registration.clone();
        assert!(matches!(serve(&dir, ticket.clone()), Err(Fault::Stale)));
        assert!(matches!(
            serve(
                &dir,
                Ticket {
                    expected: current,
                    ..ticket.clone()
                }
            ),
            Err(Fault::Stale)
        ));
        let mut k = Kernel::open(dir.join("graph.sqlite")).unwrap();
        revoke(&dir, &mut k, &ticket.actor).unwrap();
        assert!(matches!(serve(&dir, ticket.clone()), Err(Fault::Denied)));
        assert!(matches!(
            recorded(&dir, &ticket.request),
            Err(Fault::Denied)
        ));
    }
}
