use super::*;

// A scope is only a human-readable group. A trusted deployment identity
// is registered separately by the isolated launcher. An unrecognised
// deployment can be observed but cannot receive a durable business link.
#[derive(Clone, Debug, Serialize, Deserialize)]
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
#[derive(Clone, Serialize, Deserialize)]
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
    device: Id,
    pub observed: i64,
    pub request: Option<String>,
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
                "compose" => valid(&self.role) && self.identity.as_ref().is_none_or(|id| valid(id)),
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
    pub fn restore(k: &mut Kernel, device: Id) -> Outcome<Self> {
        let mut state = Self {
            fixture: device == SAMPLE,
            device,
            request: None,
            observed: 0,
            coverage: vec![],
            items: vec![],
            asking: vec![],
        };
        let fields = details(k, device)?;
        let Some(index) = fields.get(BOUND) else {
            return Ok(state);
        };
        let (request, observed, coverage, ids): (String, i64, Vec<Coverage>, Vec<Id>) =
            parse(index)?;
        state.request = Some(request.clone());
        state.observed = observed;
        state.coverage = coverage;
        for id in ids {
            let values = details(k, id)?;
            let (last, reading): (String, Reading) =
                parse(values.get(INFO).ok_or(Fault::Conflict)?)?;
            let current = last == request && (state.fixture || now() < observed + TTL);
            let editable = reading.identity.is_some() && id != 42;
            let (projects, receipt, skipped, answered): (Vec<Id>, Option<String>, bool, i64) =
                match values.get(CHOICE) {
                    Some(v) => parse(v)?,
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
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for row in &state.items {
            if row.current
                && row.editable
                && row.projects.is_empty()
                && !row.skipped
                && row.reading.source == "compose"
            {
                groups
                    .entry((&row.reading.identity, &row.reading.scope))
                    .or_default()
                    .push(row.id);
            }
        }
        // One small question at a time. Remaining services can be associated
        // explicitly from their own inspector, including a previously skipped one.
        if let Some(first) = groups.into_values().next() {
            state.asking = first.into_iter().take(6).collect()
        }
        Ok(state)
    }
    pub fn validate(&self, a: &ActionRequest) -> Outcome<()> {
        let unique = |ids: &[Id]| ids.iter().copied().collect::<BTreeSet<_>>().len() == ids.len();
        if self.request.is_none()
            || a.services.is_empty()
            || !unique(&a.services)
            || !unique(&a.projects)
            || a.services.len() > 1 && a.services != self.asking
            || a.op == "skip" && (!a.projects.is_empty() || a.services != self.asking)
            || a.projects.iter().any(|id| !PROJECTS.contains(id))
        {
            return Err(Fault::Denied);
        }
        for id in &a.services {
            let row = self
                .items
                .iter()
                .find(|r| r.id == *id && r.editable && r.current)
                .ok_or(Fault::Denied)?;
            if a.op == "assign" && a.projects.is_empty() && row.projects.is_empty() {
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
        for id in &a.services {
            let row = self
                .items
                .iter()
                .find(|r| r.id == *id)
                .ok_or(Fault::Denied)?;
            if row.answered >= c.now {
                return Err(Fault::Conflict);
            }
            for project in PROJECTS {
                let key = id + 1 + project;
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
            || observed < c.now - 30
            || observed <= self.observed
            || coverage.len() != 2
        {
            return Err(Fault::Stale);
        }
        for key in ["systemd", "compose"] {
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
        if items.iter().any(|r| !r.check()) {
            return Err(Fault::Denied);
        }
        items.sort_by_key(|r| (r.source.clone(), r.scope.clone(), r.role.clone()));
        let mut seen = BTreeSet::new();
        let mut index: BTreeMap<_, _> =
            self.items.iter().map(|i| (i.reading.key(), i.id)).collect();
        let mut next = index
            .values()
            .copied()
            .max()
            .map_or(FIRST, |id| (id + 10).max(FIRST));
        let mut assets = vec![];
        let mut links = vec![];
        let mut evidence = vec![];
        let mut ids = vec![];
        for reading in &items {
            let key = reading.key();
            if !seen.insert(key.clone()) {
                return Err(Fault::Conflict);
            }
            let matched = self.fixture && reading.source == "systemd" && reading.role == NODE;
            let id = *index.entry(key).or_insert_with(|| {
                if matched {
                    return 42;
                }
                let id = next;
                next += 10;
                id
            });
            ids.push(id);
            let name = reading.display(self.fixture);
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
        let meta = json!([c.task, observed, coverage, ids]);
        assets.push(asset(
            self.device,
            "device",
            if self.fixture {
                "东京 C"
            } else {
                "隔离 Linux"
            },
            prop(BOUND, meta.clone()),
        ));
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
        let message = if coverage.iter().all(|c| c.ok) {
            format!("自检完成，本次记录 {} 项服务。", items.len())
        } else {
            "部分来源不可用，未返回的服务保留为历史记录。".into()
        };
        Ok((message, evidence))
    }
}
