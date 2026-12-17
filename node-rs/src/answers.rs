//! A read-only projection of trusted, already attributed observations. The
//! caller authenticates the subject and loads grants locally. No client can
//! supply a grant, choose a time, or turn a detail reference into authority.
use crate::{
    access::{Action, Principal, Rule},
    controller::samples::{Requirements, valid_capacity, valid_revision},
    support::{sha, valid_id},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use time::{OffsetDateTime as Time, format_description::well_known::Rfc3339};

const SAMPLE_LIFE: i64 = 120;
const REVIEW_LIFE: i64 = 30;
type Check<T> = Result<T, &'static str>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Capacity {
    pub os: String,
    pub arch: String,
    pub cpu_threads: u32,
    pub memory_total_bytes: u64,
    pub memory_available_bytes: u64,
    pub disk_total_bytes: u64,
    pub disk_available_bytes: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub branch: Option<String>,
    pub commit: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Sample<T> {
    pub request_id: String,
    pub at: String,
    pub sampled_at: String,
    pub value: T,
}
#[derive(Clone, Debug)]
pub struct Evidence {
    pub node: String,
    pub generation: u64,
    pub project: String,
    pub service: bool,
    pub reachable: Option<bool>,
    pub capacity: Option<Sample<Capacity>>,
    pub revision: Option<Sample<Revision>>,
}
#[derive(Clone, Debug)]
pub struct Grant {
    pub node: String,
    pub generation: u64,
    pub project: String,
    pub capacity: bool,
    pub preview: bool,
    /// Project revision visibility alone does not grant task inspection.
    pub inspect_job: bool,
}
#[derive(Clone, Debug)]
pub struct Scope {
    pub source: String,
    pub agent: String,
    pub version: u64,
    pub floor: u64,
    pub issued: i64,
    pub until: i64,
    pub grants: Vec<Grant>,
    pub inspect_host: bool,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    Current,
    Expired,
    Unknown,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Preview {
    Ready,
    Unsupported,
    Denied,
    Unreachable,
    Unknown,
    Expired,
    Conflict,
    Insufficient,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CopyView {
    pub node: String,
    pub generation: u64,
    pub project: String,
    pub reference: String,
    pub reachable: Option<bool>,
    pub read_revision: bool,
    pub read_capacity: bool,
    pub capacity_state: Freshness,
    pub revision_state: Freshness,
    pub capacity: Option<Sample<Capacity>>,
    pub revision: Option<Sample<Revision>>,
    pub preview: Preview,
    pub publish: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relay {
    Required,
    VerifiedAlternative,
    Unverified,
}
#[derive(Clone, Debug)]
pub struct Job {
    pub id: String,
    pub node: String,
    pub generation: u64,
    pub project: String,
    pub revision: String,
    pub accepted: Option<bool>,
    pub complete_input: bool,
    pub needs_source: bool,
    pub result_elsewhere: bool,
    pub lookup_elsewhere: bool,
}
#[derive(Clone, Debug)]
pub struct Departure {
    pub version: u64,
    pub observed: i64,
    pub relay: Relay,
    pub complete: bool,
    pub job: Option<Job>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Task {
    Independent,
    NeedsSource,
    CheckOriginalId,
    Unverified,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Host {
    WithinScope,
    OnlyRelay,
    NeedsHandoff,
    Unknown,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Impact {
    pub action: String,
    pub observed_at: String,
    pub evidence_version: u64,
    pub whole_host: bool,
    pub task_id: Option<String>,
    pub task: Task,
    pub host: Host,
    pub unknown: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub schema: u8,
    pub source: String,
    pub agent: String,
    pub policy_version: u64,
    pub evidence_version: u64,
    pub as_of: String,
    pub valid_until: String,
    pub complete: bool,
    pub copies: Vec<CopyView>,
    pub counts: BTreeMap<Preview, usize>,
    pub versions: BTreeMap<String, Vec<String>>,
    pub impact: Option<Impact>,
}
#[derive(Clone, Debug)]
pub struct Query {
    pub project: String,
    pub input: String,
    pub requirements: String,
    pub version: u64,
    pub complete: bool,
}
fn stamp(t: i64) -> Check<String> {
    Time::from_unix_timestamp(t)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .ok_or("clock_uncertain")
}
fn instant(raw: &str) -> Check<i64> {
    Time::parse(raw, &Rfc3339)
        .map(|v| v.unix_timestamp())
        .map_err(|_| "clock_uncertain")
}
fn hex(id: &str, len: usize) -> bool {
    id.len() == len
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn commit(v: &str) -> bool {
    (hex(v, 40) || hex(v, 64)) && v.bytes().any(|b| b != b'0')
}
fn freshness<T>(s: Option<&Sample<T>>, now: i64, until: &mut i64) -> Check<Freshness> {
    let Some(s) = s else {
        return Ok(Freshness::Unknown);
    };
    if !hex(&s.request_id, 32) {
        return Err("invalid_request_id");
    }
    let received = instant(&s.at)?;
    let observed = instant(&s.sampled_at)?;
    if received > now || observed > received + 10 {
        return Err("clock_uncertain");
    }
    let expires = received.min(observed) + SAMPLE_LIFE;
    if expires <= now {
        Ok(Freshness::Expired)
    } else {
        *until = (*until).min(expires);
        Ok(Freshness::Current)
    }
}
impl Scope {
    fn check(&self, who: Principal<'_>, now: i64) -> Check<()> {
        if !valid_id(&self.source)
            || !valid_id(&self.agent)
            || who.source != self.source
            || who.agent != self.agent
            || self.version == 0
            || self.version < self.floor
            || now < self.issued
            || now >= self.until
        {
            return Err("scope_unavailable");
        }
        let mut seen = BTreeSet::new();
        for g in &self.grants {
            if !valid_id(&g.node)
                || !valid_id(&g.project)
                || g.generation == 0
                || !seen.insert((&g.node, &g.project))
            {
                return Err("invalid_grant");
            }
        }
        Ok(())
    }
    fn grant(&self, who: Principal<'_>, d: &Evidence, action: Action<'_>, now: i64) -> bool {
        Rule {
            principal: Principal {
                source: &self.source,
                agent: &self.agent,
            },
            node: &d.node,
            version: self.version,
            expires: Some(self.until),
        }
        .admits(who, &d.node, action, now, self.floor, |act| {
            self.grants.iter().any(|g| {
                g.node == d.node
                    && g.generation == d.generation
                    && g.project == d.project
                    && match act {
                        Action::Revision(p) => p == d.project,
                        Action::Capacity => g.capacity,
                        Action::Preview => g.preview,
                        Action::Review => g.inspect_job,
                        _ => false,
                    }
            })
        })
    }
}
fn impact(
    d: &Departure,
    host_scope: bool,
    job_scope: bool,
    now: i64,
    until: &mut i64,
    views: &[CopyView],
) -> Check<Impact> {
    if d.version == 0 || d.observed > now || stamp(d.observed).is_err() {
        return Err("invalid_review");
    }
    let valid = now - d.observed < REVIEW_LIFE;
    if valid {
        *until = (*until).min(d.observed + REVIEW_LIFE)
    }
    let mut unknown = Vec::new();
    let job = d.job.as_ref().filter(|_| job_scope).and_then(|j| {
        views
            .iter()
            .find(|v| v.node == j.node && v.generation == j.generation && v.project == j.project)
            .map(|v| (j, v))
    });
    let task = match job {
        Some((j, _)) if !hex(&j.id, 32) => return Err("invalid_task"),
        Some((j, _)) if j.accepted.is_none() => Task::CheckOriginalId,
        Some((j, v))
            if valid
                && v.revision_state == Freshness::Current
                && v.revision
                    .as_ref()
                    .is_some_and(|s| s.value.commit == j.revision) =>
        {
            if j.accepted == Some(true)
                && j.complete_input
                && !j.needs_source
                && j.result_elsewhere
                && j.lookup_elsewhere
            {
                Task::Independent
            } else {
                Task::NeedsSource
            }
        }
        _ => Task::Unverified,
    };
    let whole = host_scope && d.complete;
    let host = if !whole {
        unknown.push("insufficient_scope".into());
        Host::Unknown
    } else if !valid {
        unknown.push("expired_review".into());
        Host::Unknown
    } else if d.relay == Relay::Required {
        Host::OnlyRelay
    } else if task == Task::NeedsSource {
        Host::NeedsHandoff
    } else if d.relay == Relay::Unverified {
        unknown.push("unverified_path".into());
        Host::Unknown
    } else if task != Task::Independent {
        unknown.push("unverified_handoff".into());
        Host::Unknown
    } else {
        Host::WithinScope
    };
    Ok(Impact {
        action: "temporary_disconnect".into(),
        observed_at: stamp(d.observed)?,
        evidence_version: d.version,
        whole_host: whole,
        task_id: job.map(|(j, _)| j.id.clone()),
        task,
        host,
        unknown,
    })
}
/// The only projection used by both consumers. Filtering precedes every
/// aggregation, including validation errors, counts and detail identifiers.
pub fn project(
    who: Principal<'_>,
    scope: &Scope,
    q: &Query,
    data: &[Evidence],
    departure: Option<&Departure>,
    now: i64,
) -> Check<Answer> {
    scope.check(who, now)?;
    let as_of = stamp(now)?;
    if !valid_id(&q.project) || !commit(&q.input) || q.version == 0 {
        return Err("invalid_query");
    }
    let requirements = Requirements::parse(&q.requirements).ok_or("invalid_requirements")?;
    let mut until = scope.until.min(now + REVIEW_LIFE);
    let mut copies = vec![];
    let mut counts = BTreeMap::new();
    let mut versions: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for d in data {
        if d.project != q.project || !scope.grant(who, d, Action::Revision(&d.project), now) {
            continue;
        }
        if !seen.insert(&d.node) {
            return Err("duplicate_observation");
        }
        let read_capacity = scope.grant(who, d, Action::Capacity, now);
        let capacity = if read_capacity {
            d.capacity.clone()
        } else {
            None
        };
        let revision = d.revision.clone();
        if capacity
            .as_ref()
            .is_some_and(|s| !valid_capacity(&json!(s.value)))
            || revision
                .as_ref()
                .is_some_and(|s| !valid_revision(&json!(s.value)))
        {
            return Err("invalid_sample");
        }
        let capacity_state = freshness(capacity.as_ref(), now, &mut until)?;
        let revision_state = freshness(revision.as_ref(), now, &mut until)?;
        let preview = if !d.service {
            Preview::Unsupported
        } else if !scope.grant(who, d, Action::Preview, now) || !read_capacity {
            Preview::Denied
        } else if d.reachable == Some(false) {
            Preview::Unreachable
        } else if [capacity_state, revision_state].contains(&Freshness::Expired) {
            Preview::Expired
        } else if !q.complete
            || d.reachable.is_none()
            || capacity_state != Freshness::Current
            || revision_state != Freshness::Current
        {
            Preview::Unknown
        } else if revision.as_ref().is_none_or(|s| s.value.commit != q.input) {
            Preview::Conflict
        } else if capacity
            .as_ref()
            .is_none_or(|s| requirements.shortfall(&json!(s.value)) != "fits")
        {
            Preview::Insufficient
        } else {
            Preview::Ready
        };
        let mut row = CopyView {
            node: d.node.clone(),
            generation: d.generation,
            project: d.project.clone(),
            reference: String::new(),
            reachable: d.reachable,
            read_revision: true,
            read_capacity,
            capacity_state,
            revision_state,
            capacity,
            revision,
            preview,
            publish: false,
        };
        row.reference = sha(&serde_json::to_vec(&(
            who.source,
            who.agent,
            scope.version,
            q.version,
            &q.input,
            &q.requirements,
            &row,
        ))
        .map_err(|_| "encoding")?);
        if revision_state == Freshness::Current
            && let Some(s) = &row.revision
        {
            versions
                .entry(s.value.commit.clone())
                .or_default()
                .push(row.reference.clone());
        }
        *counts.entry(preview).or_default() += 1;
        copies.push(row)
    }
    copies.sort_by(|a, b| a.node.cmp(&b.node));
    for ids in versions.values_mut() {
        ids.sort()
    }
    let impact = if let Some(d) = departure.filter(|_| !copies.is_empty()) {
        let job_scope = d.job.as_ref().is_some_and(|job| {
            data.iter().any(|e| {
                e.project == q.project
                    && e.node == job.node
                    && e.generation == job.generation
                    && e.project == job.project
                    && scope.grant(who, e, Action::Review, now)
            })
        });
        if scope.inspect_host || job_scope {
            Some(impact(
                d,
                scope.inspect_host,
                job_scope,
                now,
                &mut until,
                &copies,
            )?)
        } else {
            // Do not leak even the existence, timestamp or version of an
            // unrelated review to a reader of project revisions.
            None
        }
    } else {
        None
    };
    Ok(Answer {
        schema: 1,
        source: who.source.into(),
        agent: who.agent.into(),
        policy_version: scope.version,
        evidence_version: q.version,
        as_of,
        valid_until: stamp(until)?,
        complete: q.complete,
        copies,
        counts,
        versions,
        impact,
    })
}
impl Answer {
    pub fn search(&self, s: &str) -> Vec<&CopyView> {
        self.copies
            .iter()
            .filter(|r| r.node.contains(s) || r.project.contains(s))
            .collect()
    }
    pub fn lookup(&self, reference: &str) -> Option<&CopyView> {
        self.copies.iter().find(|r| r.reference == reference)
    }
}
/// Called at the target with a fresh, local policy and observation. A matching
/// reference merely detects changes. It can never authorize a write.
pub fn recheck(
    who: Principal<'_>,
    scope: &Scope,
    q: &Query,
    current: &Evidence,
    previous: &Answer,
    reference: &str,
    now: i64,
) -> Check<()> {
    if previous.schema != 1
        || previous.source != who.source
        || previous.agent != who.agent
        || previous.policy_version != scope.version
        || previous.evidence_version != q.version
        || !previous.complete
        || now < instant(&previous.as_of)?
        || now >= instant(&previous.valid_until)?
        || previous.lookup(reference).is_none()
    {
        return Err("review_changed");
    }
    let answer = project(who, scope, q, std::slice::from_ref(current), None, now)?;
    if answer
        .lookup(reference)
        .is_none_or(|r| r.preview != Preview::Ready)
    {
        return Err("review_changed");
    }
    Ok(())
}
/// A second independent decode, followed by exact comparison with a projection
/// rebuilt from the local evidence. Extra fields and stale results are rejected.
pub fn verify(raw: &[u8], expected: &Answer) -> Check<()> {
    let value: Answer = serde_json::from_slice(raw).map_err(|_| "invalid_answer")?;
    if &value != expected || serde_json::from_slice::<Value>(raw).ok() != Some(json!(expected)) {
        return Err("answer_mismatch");
    }
    Ok(())
}
