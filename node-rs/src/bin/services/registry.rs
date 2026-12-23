use super::*;

// A scope is only a human-readable group. A trusted deployment identity
// is registered separately. Invocation and instance identities expire on
// replacement. An observation with no identity cannot be assigned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reading {
    source: String,
    scope: String,
    role: String,
    identity: Option<String>,
    instances: u32,
    running: u32,
    state: String,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Coverage {
    source: String,
    ok: bool,
    count: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    profile: String,
    observed: i64,
    coverage: Vec<Coverage>,
    items: Vec<Reading>,
}
#[derive(Clone, Serialize)]
pub struct Item {
    id: Id,
    #[serde(flatten)]
    reading: Reading,
    pub current: bool,
    editable: bool,
    projects: Vec<Id>,
    receipt: Option<String>,
    skipped: bool,
    #[serde(skip)]
    answered: i64,
}
#[derive(Clone, Serialize)]
pub struct Snapshot {
    pub fixture: bool,
    #[serde(skip)]
    live: bool,
    pub added: Vec<Id>,
    #[serde(skip)]
    known: BTreeMap<(String, String), (Id, String)>,
    #[serde(skip)]
    label: String,
    #[serde(skip)]
    pub projects: BTreeMap<Id, String>,
    device: Id,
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
    asking: Vec<Id>,
}

const FIRST: Id = 10_000;
const LIMIT: usize = 2048;
const BOUND: &str = "自检清单";
const CHOICE: &str = "用途确认";
const INFO: &str = "服务摘要";
const NODE: &str = "clusterpilot-node-c.service";

fn parse<T: serde::de::DeserializeOwned>(v: &Value) -> Outcome<T> {
    Ok(serde_json::from_value(v.clone())?)
}
fn prop(field: &str, value: Value) -> Property {
    Property {
        field: field.into(),
        value: Some(value),
        definition: Definition {
            meaning: field.into(),
            format: DataType::List,
            unit: None,
            required: false,
        },
    }
}
fn asset(id: Id, kind: &str, name: &str, property: Property) -> Asset {
    Asset {
        id,
        kind: kind.into(),
        name: name.into(),
        collections: vec![],
        categories: None,
        properties: vec![property],
    }
}
fn valid(s: &str) -> bool {
    (1..=96).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"@._:-".contains(&c))
}
fn unit(s: &str) -> bool {
    if !s.ends_with(".service") || !(9..=96).contains(&s.len()) {
        return false;
    }
    let mut bytes = s.bytes();
    while let Some(c) = bytes.next() {
        if c == b'\\' {
            if bytes.next() != Some(b'x')
                || !(0..2).all(|_| bytes.next().is_some_and(|n| n.is_ascii_hexdigit()))
            {
                return false;
            }
        } else if !c.is_ascii_alphanumeric() && !b"@._:-".contains(&c) {
            return false;
        }
    }
    true
}

impl Reading {
    fn key(&self) -> (String, String, String) {
        (
            self.source.clone(),
            self.identity
                .as_ref()
                .map(|s| format!("id:{s}"))
                .unwrap_or_else(|| format!("unknown:{}", self.scope)),
            self.role.clone(),
        )
    }
    fn check(&self) -> bool {
        valid(&self.scope)
            && self.instances > 0
            && self.instances <= 4096
            && self.running <= self.instances
            && (self.running > 0) == (self.state == "running")
            && matches!(
                self.state.as_str(),
                "failed" | "running" | "inactive" | "exited" | "other"
            )
            && match self.source.as_str() {
                "docker" | "compose" => {
                    valid(&self.role) && self.identity.as_ref().is_none_or(|id| valid(id))
                }
                "systemd" => {
                    unit(&self.role)
                        && self.scope == "system"
                        && self
                            .identity
                            .as_ref()
                            .is_none_or(|name| valid(name) || unit(name))
                        && self.instances == 1
                }
                _ => false,
            }
    }
    fn display(&self, sample: bool) -> &str {
        match (sample, self.source.as_str(), self.role.as_str()) {
            (true, "systemd", NODE) => "东京节点服务",
            (true, "systemd", "redis.service") => "Redis",
            (_, "systemd", role) => role.strip_suffix(".service").unwrap_or(role),
            _ => &self.role,
        }
    }
}
impl Snapshot {
    pub fn restore(k: &mut Kernel, device: Id, live: bool, fixture: bool) -> Outcome<Self> {
        let fields = details(k, device)?;
        let label = if live {
            fields
                .get("自检设备")
                .and_then(Value::as_str)
                .ok_or(Fault::Denied)?
                .to_owned()
        } else if fixture {
            "东京 C".into()
        } else {
            "隔离 Linux".into()
        };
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
            label,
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
        let Some(index) = fields.get(BOUND) else {
            return Ok(state);
        };
        let (request, observed, coverage, ids): (String, i64, Vec<Coverage>, Vec<Id>) =
            parse(index)?;
        state.request = Some(request.clone());
        state.observed = observed;
        state.coverage = coverage;
        let current_ids = if live {
            let (current, added): (BTreeSet<Id>, Vec<Id>) =
                parse(fields.get("本次观察").ok_or(Fault::Conflict)?)?;
            state.added = added;
            Some(current)
        } else {
            None
        };
        for id in ids {
            let values = details(k, id)?;
            let (last, reading): (String, Reading) =
                parse(values.get(INFO).ok_or(Fault::Conflict)?)?;
            let current = current_ids
                .as_ref()
                .map_or(last == request, |ids| ids.contains(&id))
                && (live || state.fixture || now() < observed + TTL);
            let allocated = (first..first + LIMIT as Id * 10).contains(&id);
            let editable = reading.identity.is_some() && allocated;
            let (projects, receipt, skipped, answered): (Vec<Id>, Option<String>, bool, i64) =
                match values.get(CHOICE) {
                    Some(v) => parse(v)?,
                    None if shared && !allocated => (vec![1], None, false, 0),
                    None => (vec![], None, false, 0),
                };
            state.items.push(Item {
                id,
                reading,
                current,
                editable,
                projects,
                receipt,
                skipped,
                answered,
            });
        }
        state.asking = state.questions().into_iter().next().unwrap_or_default();
        Ok(state)
    }
    // Group only the question. A Compose scope labels a deployment on one
    // device, never an identity. Keep ambiguous duplicate roles separate.
    pub(super) fn questions(&self) -> Vec<Vec<Id>> {
        let mut groups = BTreeMap::<_, Vec<&Item>>::new();
        for row in &self.items {
            let r = &row.reading;
            if row.current
                && row.editable
                && row.projects.is_empty()
                && !row.skipped
                && (!self.live || r.running > 0)
                && (r.source == "compose" || self.live && r.source == "docker")
            {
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
    ) -> Outcome<(String, Vec<Edit>)> {
        let mut edits = vec![];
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
            let row = self
                .items
                .iter()
                .find(|r| r.id == *id)
                .ok_or(Fault::Denied)?;
            if row.answered >= c.now {
                return Err(Fault::Conflict);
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
                    (true, false) => edits.push(Edit::Remove(Key::Link(key))),
                    (false, true) => edits.push(Edit::Put(Fact::link(
                        key,
                        project,
                        Kind::Related("使用".into()),
                        *id,
                    ))),
                    _ => (),
                }
            }
            edits.push(Edit::Put(attribute(
                *id,
                CHOICE,
                json!([a.projects, c.task, skip || a.projects.is_empty(), c.now]),
            )));
        }
        k.trace_tool(
            c,
            "owner_choice",
            json!({"at":a.at,"device":a.device,"request":a.request,
              "services":a.services,"projects":a.projects,"op":a.op}),
        )?;
        let batch = Batch {
            at: k.stamp(c)?,
            evidence: format!(
                "用户确认 · {} · 自检 {}",
                c.task,
                self.request.as_deref().unwrap_or_default()
            ),
            changes: edits,
        };
        k.confirm(c, &batch)?;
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
        if items
            .iter()
            .any(|r| !r.check() || (!self.live && r.source == "docker"))
        {
            return Err(Fault::Denied);
        }
        items.sort_by_key(|r| (r.source.clone(), r.scope.clone(), r.role.clone()));
        let mut seen = BTreeSet::new();
        let mut index: BTreeMap<_, _> =
            self.items.iter().map(|i| (i.reading.key(), i.id)).collect();
        let mut next = index
            .values()
            .copied()
            .filter(|id| (self.first..self.first + LIMIT as Id * 10).contains(id))
            .max()
            .map_or(self.first, |id| id + 10);
        let mut assets = vec![];
        let mut links = vec![];
        let mut evidence = vec![];
        let mut ids = vec![];
        let previous: BTreeMap<_, _> = self.items.iter().map(|i| (i.id, &i.reading)).collect();
        let mut added = vec![];
        for reading in &items {
            let key = reading.key();
            if !seen.insert(key.clone()) {
                return Err(Fault::Conflict);
            }
            let known = if reading.source == "systemd" {
                reading
                    .identity
                    .as_ref()
                    .and_then(|id| self.known.get(&(reading.role.clone(), id.clone())))
            } else {
                None
            };
            let matched = known.is_some()
                || self.fixture && reading.source == "systemd" && reading.role == NODE;
            let id = *index.entry(key).or_insert_with(|| {
                if matched {
                    return known.map_or(42, |k| k.0);
                }
                let id = next;
                next += 10;
                id
            });
            ids.push(id);
            if self.live && previous.get(&id) == Some(&reading) {
                continue;
            }
            if !previous.contains_key(&id) && !matched {
                added.push(id);
            }
            let name = known.map_or_else(|| reading.display(self.fixture), |k| k.1.as_str());
            let value = json!([c.task, reading]);
            assets.push(asset(id, "service", name, prop(INFO, value.clone())));
            evidence.push(Edit::Put(attribute(id, INFO, value)));
            evidence.push(Edit::Put(Fact::object(
                id,
                Class::Entity("service".into()),
                name,
            )));
            if !matched {
                links.push(Fact::link(id + 1, id, Kind::HostedOn, self.device));
            }
        }
        for item in &self.items {
            if !seen.contains(&item.reading.key()) {
                ids.push(item.id)
            }
        }
        if ids.len() > LIMIT {
            return Err(Fault::Invalid("lab limit"));
        }
        let mut device_properties = vec![];
        if self.live {
            let observation = json!([&ids[..items.len()], added]);
            device_properties.push(prop("本次观察", observation.clone()));
            evidence.push(Edit::Put(attribute(self.device, "本次观察", observation)));
        }
        let meta = json!([c.task, observed, coverage, ids]);
        assets.push(asset(
            self.device,
            "device",
            &self.label,
            prop(BOUND, meta.clone()),
        ));
        assets
            .last_mut()
            .unwrap()
            .properties
            .extend(device_properties);
        evidence.push(Edit::Put(attribute(self.device, BOUND, meta)));
        evidence.extend(links.iter().cloned().map(Edit::Put));
        k.trace_tool(
            c,
            "service_summary",
            json!({"source":profile,"device":self.device,
            "request":c.task,"coverage":coverage,"observed":observed,"count":items.len()}),
        )?;
        // These are dated historical receipts. Freshness of a live state is
        // checked separately. No delta ever purges a previous user decision.
        let result = k.discover(
            c,
            &Inventory {
                source: profile.into(),
                sequence: observed,
                observed,
                until: i64::MAX,
                assets,
                links,
            },
        )?;
        if !result.retained.is_empty() {
            return Err(Fault::Conflict);
        }
        let added = added.len();
        let message = if self.live && coverage.iter().all(|c| c.ok) {
            format!("自检完成，共 {} 项服务，新增 {added} 项。", items.len())
        } else if coverage.iter().all(|c| c.ok) {
            format!("自检完成，本次记录 {} 项服务。", items.len())
        } else {
            "部分来源不可用，未返回的服务保留为历史记录。".into()
        };
        Ok((message, evidence))
    }
}
