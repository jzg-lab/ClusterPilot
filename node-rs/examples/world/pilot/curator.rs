//! Optional semantic follow-up. A reviewer selects evidence to check, with
//! no grant to execute an operation or to author a missing registration.
use super::*;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum ConceptAdvice {
    Check { question: String },
    Defer {},
}

/// The owner explicitly requests a semantic follow-up. The model can only
/// leave a question about missing evidence, never decide membership.
pub fn check_concept(
    k: &mut Kernel,
    dir: &Path,
    id: &str,
    port: u16,
    model: &str,
    concept: Id,
) -> Outcome<Value> {
    let report = review(k, dir, id)?;
    let key = Key::Object(concept);
    if !report
        .knowledge
        .as_ref()
        .is_some_and(|c| c.paired && c.concepts.contains_key(&concept))
        || !report.review.findings.iter().any(|f| {
            f.key == key && matches!(f.verdict, Verdict::MissingEvidence | Verdict::Disputed)
        })
    {
        return Ok(json!({"calls":0,"reason":"no_pending_concept"}));
    }
    let mut c = Context {
        subject: "reviewer",
        task: id,
        now: now(),
    };
    if let Some(note) = k.review_note(&c, &key)? {
        return Ok(json!({"calls":0,"reused":true,"note":note}));
    }
    let at = report.review.at;
    let brief = k.concept_brief(&c, &at, concept)?;
    let mut pi = Pi {
        port,
        model,
        usage: vec![],
    };
    let note = match pi.ask::<ConceptAdvice>(&brief)? {
        ConceptAdvice::Check { question } => format!("待核实 · {question}"),
        ConceptAdvice::Defer {} => "等待新的独立依据".into(),
    };
    // note_pending rechecks both the graph version and the finding.
    c.now = now();
    k.note_pending(&c, &key, &at, &note)?;
    Ok(json!({"calls":1,"brief":brief,"note":note,"usage":pi.usage,"changed_by_model":false}))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    ServiceRegistry,
    BuildHistory,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Suggestion {
    Check { source: Source },
    Defer {},
}

impl Suggestion {
    fn note(self) -> String {
        let step = match self {
            Self::Check {
                source: Source::ServiceRegistry,
            } => "补查长期分工登记",
            Self::Check {
                source: Source::BuildHistory,
            } => "补查原始构建记录",
            Self::Defer {} => "等待新的独立依据",
        };
        format!("{step}。中继关系不能证实长期构建职责。")
    }
}

pub fn explain(k: &mut Kernel, dir: &Path, id: &str, port: u16, model: &str) -> Outcome<Value> {
    let current = review(k, dir, id)?;
    let key = Key::Link(BUILDER);
    let Some(finding) = current.review.findings.iter().find(|f| {
        f.key == key && matches!(f.verdict, Verdict::MissingEvidence | Verdict::Disputed)
    }) else {
        return Ok(json!({"calls":0,"reason":"no_unresolved_build_assignment"}));
    };
    let mut c = Context {
        subject: "reviewer",
        task: id,
        now: now(),
    };
    if let Some(note) = k.review_note(&c, &key)? {
        return Ok(json!({"calls":0,"reused":true,"note":note}));
    }
    let journal = k.journal(&c)?;
    let proposed = Fact::link(BUILDER, RELAY, Kind::Builds, PROJECT);
    let edited = journal.operations.iter().any(|o| {
        o.actor != c.subject && o.delta.after.as_ref().is_some_and(|d| d.fact == proposed)
    });
    let recorded = journal.actions.iter().any(|a| {
        matches!(&a.event,Event::Tool{name,result}
            if name=="record_builder" && result["written"]==true)
    });
    let at = current.review.at;
    let relay = k.query(
        &ctx("reviewer", "check-neighbor", now()),
        Query::Relation {
            at: at.clone(),
            id: 2,
        },
    )?;
    if !edited
        || !recorded
        || !relay
            .facts
            .iter()
            .any(|d| d.fact == Fact::link(2, RELAY, Kind::Relay, HOST))
    {
        return Ok(json!({"calls":0,"reason":"incomplete_history"}));
    }
    let brief = json!({"task_check":{"edit":"builds", "trace":"record_builder", "neighbor":"relay","status":finding.verdict}});
    let mut pi = Pi {
        port,
        model,
        usage: vec![],
    };
    let observed = catalog(&db(dir)?)?.relay_builds;
    let advice: Suggestion = pi.ask(&brief)?;
    let note = advice.note();
    // No SQLite transaction or graph lock spans the model call.
    let mut conn = db(dir)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    c.now = now();
    if catalog(&tx)?.relay_builds != observed || k.stamp(&c)? != at {
        return Err(Fault::Stale);
    }
    k.note_pending(&c, &key, &at, &note)?;
    tx.commit()?;
    Ok(json!({"calls":1,"brief":brief,"note":note,"usage":pi.usage,"changed_by_model":false}))
}
