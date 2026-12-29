use super::*;
use clusterpilot_node::service_inventory::{
    Coverage, Reading,
    records::{self, Item},
};

pub(super) use clusterpilot_node::service_inventory::Report;

#[derive(Clone, Serialize)]
pub struct Snapshot {
    pub fixture: bool,
    #[serde(skip)]
    live: bool,
    pub added: Vec<Id>,
    #[serde(skip)]
    known: BTreeMap<(String, String), (Id, String)>,

    #[serde(skip)]
    pub projects: BTreeMap<Id, String>,
    pub device: Id,
    // Per-source allocation ranges are assigned during enrollment. IDs in
    // the release projection (including u32::MAX) stay outside these ranges.
    #[serde(skip)]
    first: Id,
    #[serde(skip)]
    project_index: Id,
    pub observed: i64,
    pub request: Option<String>,
    // The graph request stays stable when the latest check only confirmed
    // existing facts. This separate receipt is the last actual device read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_request: Option<String>,
    coverage: Vec<Coverage>,
    pub items: Vec<Item>,
    pub asking: Vec<Id>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Summary {
    request: String,
    observed: i64,
    coverage: Vec<Coverage>,
    current: usize,
    total: usize,
}

const FIRST: Id = 10_000;
const LIMIT: usize = 2048;
const BOUND: &str = "自检清单";
const CHOICE: &str = "用途确认";

const NODE: &str = "clusterpilot-node-c.service";

fn parse<T: serde::de::DeserializeOwned>(v: &Value) -> Outcome<T> {
    Ok(serde_json::from_value(v.clone())?)
}
fn display(reading: &Reading, sample: bool) -> &str {
    match (sample, reading.source.as_str(), reading.role.as_str()) {
        (true, "systemd", NODE) => "东京节点服务",
        (true, "systemd", "redis.service") => "Redis",
        (_, "systemd", role) => role.strip_suffix(".service").unwrap_or(role),
        _ => &reading.role,
    }
}

impl Snapshot {
    pub fn restore(
        k: &mut Kernel,
        db: &rusqlite::Connection,
        device: Id,
        live: bool,
        fixture: bool,
    ) -> Outcome<Self> {
        let fields = details(k, device)?;
        if live && fields.get("自检设备").and_then(Value::as_str).is_none() {
            return Err(Fault::Denied);
        }
        let first = fields
            .get("服务起点")
            .map(parse::<Id>)
            .transpose()?
            .unwrap_or(FIRST);
        let shared = fields.contains_key("服务起点");
        let project_index = if shared { 1 } else { device };
        let projects = if live {
            let shared_fields;
            let fields = if shared {
                shared_fields = details(k, project_index)?;
                &shared_fields
            } else {
                &fields
            };
            match fields.get("自检项目") {
                Some(value) => parse(value)?,
                None => BTreeMap::from([(1, "ClusterPilot".to_owned())]),
            }
        } else {
            BTreeMap::from([
                (1, "ClusterPilot".into()),
                (2, "客户相册".into()),
                (3, "工作室官网".into()),
            ])
        };
        let mut state = Self {
            fixture,
            live,
            first,
            project_index,
            added: vec![],
            known: if let Some(v) = fields.get("自检映射") {
                parse::<Vec<((String, String), (Id, String))>>(v)?
                    .into_iter()
                    .collect()
            } else {
                BTreeMap::new()
            },
            projects,
            device,
            request: None,
            last_request: None,
            observed: 0,
            coverage: vec![],
            items: vec![],
            asking: vec![],
        };
        let (items, added) = records::load(db, device)?;
        let Some(index) = fields.get(BOUND) else {
            if !items.is_empty() {
                return Err(Fault::Conflict);
            }
            return Ok(state);
        };
        // A legacy array requires an explicit offline copy. Never compact a
        // running workspace in place or confuse a partial migration with empty.
        let summary: Summary = parse(index)?;
        let mut identities = BTreeSet::new();
        let mut sources = BTreeSet::new();
        if items.len() != summary.total
            || items.len() > LIMIT
            || summary.current > 512
            || items.iter().filter(|r| r.current).count() != summary.current
            || !summary.coverage.iter().any(|c| c.ok)
            || summary.coverage.iter().any(|c| {
                !matches!(c.source.as_str(), "systemd" | "compose" | "docker")
                    || !sources.insert(&c.source)
                    || !c.ok && c.count != 0
                    || c.count
                        != items
                            .iter()
                            .filter(|r| r.current && r.reading.source == c.source)
                            .count()
            })
            || items.iter().any(|r| {
                let allocated =
                    (first..first + LIMIT as Id * 10).contains(&r.id) && (r.id - first) % 10 == 0;
                let registered = state.registered(&r.reading);
                (r.current && !sources.contains(&r.reading.source))
                    || r.awaiting_source
                        && (r.current
                            || summary
                                .coverage
                                .iter()
                                .any(|c| c.ok && c.source == r.reading.source))
                    || (!allocated && (registered != Some(r.id) || r.object != Some(r.id)))
                    || (allocated && registered.is_some())
                    || r.editable != (allocated && r.reading.identity.is_some())
                    || !identities.insert(r.reading.key())
                    || r.projects.iter().any(|id| !state.projects.contains_key(id))
            })
        {
            return Err(Fault::Conflict);
        }
        state.request = Some(summary.request);
        state.observed = summary.observed;
        state.coverage = summary.coverage;
        state.added = added;
        state.items = items;
        state.asking = state.questions().into_iter().next().unwrap_or_default();
        Ok(state)
    }
    // Expiry affects reads and choices only. Diffs compare with the actual
    // last report, even if a lab sample expired between two collections.
    pub(super) fn expired(&self, t: i64) -> bool {
        !self.live && !self.fixture && self.request.is_some() && t >= self.observed + TTL
    }
    pub(super) fn at_time(mut self: Rc<Self>, t: i64) -> Rc<Self> {
        if self.expired(t) {
            let sample = Rc::make_mut(&mut self);
            for row in &mut sample.items {
                row.current = false;
            }
            sample.asking.clear();
            sample.added.clear();
        }
        self
    }
    fn registered(&self, reading: &Reading) -> Option<Id> {
        if reading.source != "systemd" {
            return None;
        }
        let id = reading.identity.as_ref()?;
        self.known
            .get(&(reading.role.clone(), id.clone()))
            .map(|p| p.0)
            .or_else(|| (self.fixture && reading.role == NODE && id == NODE).then_some(42))
    }
    pub(super) fn pending(&self, row: &Item) -> bool {
        let r = &row.reading;
        row.current
            && row.editable
            && row.projects.is_empty()
            && !row.skipped
            && (!self.live || r.running > 0)
            && (r.source == "compose" || self.live && r.source == "docker")
    }
    // Group only the question. A Compose scope labels a deployment on one
    // device, never an identity. Keep ambiguous duplicate roles separate.
    pub(super) fn questions(&self) -> Vec<Vec<Id>> {
        let mut groups = BTreeMap::<_, Vec<&Item>>::new();
        for row in &self.items {
            let r = &row.reading;
            if self.pending(row) {
                let key = if self.shared() && r.source == "compose" {
                    (None, &r.scope, None)
                } else {
                    (
                        r.identity.as_ref(),
                        &r.scope,
                        (r.source == "docker").then_some(row.id),
                    )
                };
                groups.entry(key).or_default().push(row);
            }
        }
        let mut batches = Vec::new();
        for rows in groups.into_values() {
            let roles: BTreeSet<_> = rows.iter().map(|r| &r.reading.role).collect();
            if roles.len() != rows.len() {
                batches.extend(rows.into_iter().map(|row| vec![row.id]));
            } else {
                for batch in rows.chunks(6) {
                    batches.push(batch.iter().map(|row| row.id).collect());
                }
            }
        }
        batches
    }
    pub(super) fn covers(&self, source: Option<&str>) -> bool {
        source.map_or_else(
            || self.complete(),
            |name| self.coverage.iter().any(|c| c.source == name && c.ok),
        )
    }
    pub(super) fn summary(&self) -> Value {
        let current = self.items.iter().filter(|r| r.current).count();
        let mut summary = json!({"device":self.device,"request":self.request,"observed":self.observed,
            "coverage":self.coverage,"current":current,"history":self.items.len()-current});
        if let Some(last) = &self.last_request {
            summary["last_request"] = json!(last);
        }
        summary
    }
    pub fn shared(&self) -> bool {
        self.live && self.project_index != self.device
    }
    pub fn complete(&self) -> bool {
        !self.coverage.is_empty() && self.coverage.iter().all(|c| c.ok)
    }
    pub fn same_report(&self, report: Report) -> bool {
        let key = |r: &Reading| (r.source.clone(), r.scope.clone(), r.role.clone());
        let mut rows = report.items;
        rows.sort_by_key(key);
        self.coverage.len() == report.coverage.len()
            && self.coverage.iter().all(|c| report.coverage.contains(c))
            && self
                .items
                .iter()
                .filter(|r| r.current)
                .map(|r| &r.reading)
                .eq(rows.iter())
    }
    pub fn validate(&self, a: &ActionRequest) -> Outcome<()> {
        let unique = |ids: &[Id]| ids.iter().copied().collect::<BTreeSet<_>>().len() == ids.len();
        if let Some(name) = &a.new_project
            && (!self.live
                || a.op != "assign"
                || name.trim() != name
                || name.is_empty()
                || name.chars().count() > 60
                || name.chars().any(char::is_control)
                || self.projects.len() >= 100
                || self.projects.values().any(|n| n == name))
        {
            return Err(Fault::Denied);
        }
        if self.request.is_none()
            || a.services.is_empty()
            || !unique(&a.services)
            || !unique(&a.projects)
            || a.services.len() > 1
                && a.services != self.asking
                && !(self.shared()
                    && a.op == "assign"
                    && a.services.len() <= 6
                    && self
                        .questions()
                        .iter()
                        .any(|group| a.services.iter().all(|id| group.contains(id))))
            || a.op == "skip" && (!a.projects.is_empty() || a.services != self.asking)
            || a.projects.iter().any(|id| !self.projects.contains_key(id))
        {
            return Err(Fault::Denied);
        }
        for id in &a.services {
            let row = self
                .items
                .iter()
                .find(|r| r.id == *id && r.editable && r.current)
                .ok_or(Fault::Denied)?;
            if a.op == "assign"
                && a.new_project.is_none()
                && a.projects.is_empty()
                && row.projects.is_empty()
            {
                return Err(Fault::Denied);
            }
        }
        Ok(())
    }
    pub fn answer(
        &self,
        k: &mut Kernel,
        c: &Context<'_>,
        a: &ActionRequest,
        delegation: Option<&str>,
    ) -> Outcome<(String, Vec<Edit>)> {
        let mut edits = vec![];
        let mut removals = BTreeMap::new();
        let mut items = self.items.clone();
        let skip = a.op == "skip";
        let mut projects = self.projects.clone();
        if let Some(name) = &a.new_project {
            let id = *a.projects.last().ok_or(Fault::Denied)?;
            projects.insert(id, name.clone());
            edits.push(Edit::Put(Fact::object(
                id,
                Class::Entity("project".into()),
                name,
            )));
            edits.push(Edit::Put(Fact::Layer {
                object: id,
                layer: "projects".into(),
            }));
            edits.push(Edit::Put(attribute(
                self.project_index,
                "自检项目",
                json!(projects),
            )));
        }
        for id in &a.services {
            let row = items
                .iter_mut()
                .find(|r| r.id == *id)
                .ok_or(Fault::Denied)?;
            if row.answered >= c.now {
                return Err(Fault::Conflict);
            }
            // Only a recorded project choice needs a new independent identity.
            // Use the reserved slot, keeping the catalog key stable on promotion.
            if !skip && row.object.is_none() {
                row.object = Some(*id);
                edits.push(Edit::Put(Fact::object(
                    *id,
                    Class::Entity("service".into()),
                    display(&row.reading, self.fixture),
                )));
                edits.push(Edit::Put(Fact::Layer {
                    object: *id,
                    layer: "services".into(),
                }));
                edits.push(Edit::Put(Fact::link(
                    id + 1,
                    *id,
                    Kind::HostedOn,
                    self.device,
                )));
            }
            for &project in projects.keys() {
                let key = if self.live {
                    50_000_000 + id * 128 + project.saturating_sub(1000)
                } else {
                    id + 1 + project
                };
                match (
                    row.projects.contains(&project),
                    a.projects.contains(&project),
                ) {
                    (true, false) => {
                        removals.insert(
                            key,
                            Fact::link(key, project, Kind::Related("使用".into()), *id),
                        );
                        edits.push(Edit::Remove(Key::Link(key)))
                    }
                    (false, true) => edits.push(Edit::Put(Fact::link(
                        key,
                        project,
                        Kind::Related("使用".into()),
                        *id,
                    ))),
                    _ => (),
                }
            }
            row.projects.clone_from(&a.projects);
            row.skipped = skip || row.projects.is_empty();
            row.answered = c.now;
            row.receipt = Some(c.task.into());
            if row.object.is_some() {
                edits.push(Edit::Put(attribute(
                    *id,
                    CHOICE,
                    json!([a.projects, c.task, row.skipped, c.now]),
                )));
            }
        }
        if skip {
            edits.push(Edit::Put(attribute(
                self.device,
                "上次跳过",
                json!({"request":c.task,"count":a.services.len()}),
            )));
        }
        k.trace_tool(
            c,
            if delegation.is_some() {
                "assistant_choice"
            } else {
                "owner_choice"
            },
            json!({"at":a.at,"device":a.device,"request":a.request,
              "services":a.services,"projects":a.projects,"op":a.op,"grant":delegation}),
        )?;
        let batch = Batch {
            at: k.stamp(c)?,
            evidence: format!(
                "{} · {} · 自检 {}",
                if delegation.is_some() {
                    "助手获授权关联"
                } else {
                    "用户确认"
                },
                c.task,
                self.request.as_deref().unwrap_or_default()
            ),
            changes: edits,
        };
        let plan = k.preview(c, &batch)?;
        for change in &plan.changes {
            if let Some(prior) = &change.before {
                match &prior.fact {
                    Fact::Object { .. } => return Err(Fault::Conflict),
                    Fact::Link { id, .. }
                        if change.after.is_some()
                            || removals.remove(id).as_ref() != Some(&prior.fact) =>
                    {
                        return Err(Fault::Conflict);
                    }
                    _ => (),
                }
            }
        }
        if !removals.is_empty() {
            return Err(Fault::Conflict);
        }
        records::Update {
            device: self.device,
            before: &self.items,
            after: &items,
            added: &self.added,
        }
        .commit(k, c, &batch)?;
        Ok((
            if skip {
                "已跳过，可在服务详情中补充。".into()
            } else if a.projects.is_empty() {
                "已移除确认过的关联。".into()
            } else {
                format!("已更新 {} 项服务的项目归属。", a.services.len())
            },
            batch.changes,
        ))
    }
    pub fn ingest(
        &self,
        k: &mut Kernel,
        c: &Context<'_>,
        profile: &str,
        report: Report,
        initial_archive: bool,
    ) -> Outcome<(String, Vec<Edit>)> {
        let Report {
            profile: origin,
            observed,
            coverage,
            mut items,
        } = report;
        if origin != profile
            || items.len() > 512
            || observed > c.now
            || observed
                < c.now
                    - if initial_archive {
                        86400
                    } else if self.live {
                        75
                    } else {
                        30
                    }
            || observed <= self.observed
            || (!self.live && coverage.len() != 2)
        {
            return Err(Fault::Stale);
        }
        // The live envelope has already been checked against its variable
        // grant. The isolated replay always requires both original sources.
        for key in ["systemd", "compose"].into_iter().filter(|_| !self.live) {
            let claim = coverage
                .iter()
                .find(|r| r.source == key)
                .ok_or(Fault::Denied)?;
            if claim.count != items.iter().filter(|r| r.source == key).count()
                || !claim.ok && claim.count != 0
            {
                return Err(Fault::Conflict);
            }
        }
        if !coverage.iter().any(|c| c.ok) {
            return Err(Fault::Invalid("no service source responded"));
        }
        if items
            .iter()
            .any(|r| !r.check() || (!self.live && r.source == "docker"))
        {
            return Err(Fault::Denied);
        }
        items.sort_by_key(|r| (r.source.clone(), r.scope.clone(), r.role.clone()));
        let mut seen = BTreeSet::new();
        let index: BTreeMap<_, _> = self.items.iter().map(|i| (i.reading.key(), i.id)).collect();
        let mut next = index
            .values()
            .copied()
            .filter(|id| (self.first..self.first + LIMIT as Id * 10).contains(id))
            .max()
            .map_or(self.first, |id| id + 10);
        let mut rows = Vec::with_capacity(items.len());
        let previous: BTreeMap<_, _> = self.items.iter().map(|i| (i.id, i)).collect();
        let mut added = vec![];
        let mut used = BTreeSet::new();
        let count = items.len();
        for reading in items {
            let key = reading.key();
            if !seen.insert(key.clone()) {
                return Err(Fault::Conflict);
            }
            let registered = self.registered(&reading);
            let id = if let Some(old) = index.get(&key) {
                *old
            } else if let Some(id) = registered {
                id
            } else {
                if next >= self.first + LIMIT as Id * 10 {
                    return Err(Fault::Invalid("service limit"));
                }
                let id = next;
                next += 10;
                added.push(id);
                id
            };
            if !used.insert(id) {
                return Err(Fault::Conflict);
            }
            let mut item = match previous.get(&id) {
                Some(row) if row.reading.key() == key => (*row).clone(),
                Some(_) => return Err(Fault::Conflict),
                None => Item {
                    id,
                    object: registered,
                    editable: reading.identity.is_some() && registered.is_none(),
                    projects: if (self.shared() || self.fixture) && registered.is_some() {
                        vec![1]
                    } else {
                        vec![]
                    },
                    skipped: false,
                    receipt: None,
                    answered: 0,
                    current: true,
                    awaiting_source: false,
                    reading: reading.clone(),
                },
            };
            item.current = true;
            item.awaiting_source = false;
            item.reading = reading;
            rows.push(item);
        }
        for row in &self.items {
            if !used.contains(&row.id) {
                // A partial sample postpones the comparison until this source responds.
                let awaiting_source = (row.current || row.awaiting_source)
                    && !coverage
                        .iter()
                        .any(|c| c.ok && c.source == row.reading.source);
                rows.push(Item {
                    current: false,
                    awaiting_source,
                    ..row.clone()
                });
            }
        }
        if rows.len() > LIMIT {
            return Err(Fault::Invalid("service limit"));
        }
        let summary = Summary {
            request: c.task.into(),
            observed,
            coverage,
            current: count,
            total: rows.len(),
        };
        let evidence = vec![Edit::Put(attribute(
            self.device,
            BOUND,
            serde_json::to_value(&summary)?,
        ))];
        let batch = Batch {
            at: k.stamp(c)?,
            evidence: format!("{profile} #{observed} · {}", c.task),
            changes: evidence.clone(),
        };
        k.trace_tool(
            c,
            "service_summary",
            json!({"source":profile,"device":self.device,"request":c.task,
            "coverage":summary.coverage,"observed":observed,"count":count,"added":added.len()}),
        )?;
        records::Update {
            device: self.device,
            before: &self.items,
            after: &rows,
            added: &added,
        }
        .commit(k, c, &batch)?;
        let added = added.len();
        let message = if self.live && summary.coverage.iter().all(|c| c.ok) {
            format!("自检完成，共 {count} 项服务，新增 {added} 项。")
        } else if summary.coverage.iter().all(|c| c.ok) {
            format!("自检完成，本次记录 {count} 项服务。")
        } else {
            "部分来源不可用，未返回的服务保留为历史记录。".into()
        };
        Ok((message, evidence))
    }
}
