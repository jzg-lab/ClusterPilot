//! One registered project graph, disjoint device slots, shared project choices.
use super::*;
#[path = "access.rs"]
mod access;
use std::io::Read;

type Mapping = ((String, String), (Id, String));

#[derive(Deserialize, Clone)]
pub(super) struct Member {
    pub node: String,
    pub profile: String,
    pub until: i64,
    pub sources: BTreeSet<String>,
    pub units: BTreeMap<String, Id>,
}

impl Member {
    pub(super) fn single(node: String, profile: String, until: i64) -> Self {
        Self {
            node,
            profile,
            until,
            sources: BTreeSet::new(),
            units: BTreeMap::new(),
        }
    }
    pub(super) fn lookup(&self, base: &[Fact]) -> Outcome<(Id, String)> {
        if !valid_id(&self.node) || !valid_id(&self.profile) || self.profile == "sample" {
            return Err(Fault::Denied);
        }
        let mut ids = base.iter().filter_map(|f| match f {
            Fact::Attribute {
                object,
                field,
                value,
                ..
            } if field == "设备编号" && value == &self.node => Some(*object),
            _ => None,
        });
        let device = ids.next().ok_or(Fault::Denied)?;
        if ids.next().is_some() {
            return Err(Fault::Conflict);
        }
        base.iter()
            .find_map(|f| match f {
                Fact::Object {
                    id,
                    class: Class::Entity(kind),
                    name,
                    ..
                } if *id == device && kind == "device" => Some((device, name.clone())),
                _ => None,
            })
            .ok_or(Fault::Denied)
    }
    pub(super) fn known(&self, base: &[Fact], device: Id) -> Outcome<Vec<Mapping>> {
        let mut known = BTreeMap::new();
        let mut bound = BTreeSet::new();
        let deployed = |id| {
            base.iter().any(|e|matches!(e,Fact::Link{source,target,kind:Kind::HostedOn,until:None,..} if *source==id && *target==device))
        };
        let mut add = |key, object| -> Outcome<()> {
            let name = base
                .iter()
                .find_map(|row| match row {
                    Fact::Object {
                        id,
                        class: Class::Entity(kind),
                        name,
                        ..
                    } if *id == object && kind == "service" => Some(name.clone()),
                    _ => None,
                })
                .ok_or(Fault::Denied)?;
            if !deployed(object)
                || !bound.insert(object)
                || known.insert(key, (object, name)).is_some()
            {
                return Err(Fault::Conflict);
            }
            Ok(())
        };
        for (unit, &object) in &self.units {
            // Both the unit mapping and original project edge are approved
            // independently of any device report or user-entered name.
            if !base
                .iter()
                .any(|e| matches!(e,Fact::Link{source:1,target,kind:Kind::Related(_),until:None,..} if *target==object))
            {
                return Err(Fault::Denied);
            }
            add((unit.clone(), format!("registered-{object}")), object)?;
        }
        for f in base {
            if let Fact::Attribute {
                object,
                field,
                value,
                ..
            } = f
                && field == "自检登记"
                && *object < 1000
                && deployed(*object)
            {
                add(serde_json::from_value(value.clone())?, *object)?;
            }
        }
        Ok(known.into_iter().collect())
    }
    fn active(&self) -> bool {
        self.until > now()
    }
}

struct Fleet {
    workspace: Workspace,
    devices: BTreeMap<Id, Member>,
    cache: BTreeMap<Id, (Stamp, Rc<Snapshot>)>,
    chat_key: Option<(String, String)>,
}

impl Fleet {
    fn open(path: &Path, members: Vec<Member>, base: Vec<Fact>, seed: bool) -> Outcome<Self> {
        if members.is_empty() || members.len() > 16 || path.exists() == seed {
            return Err(Fault::Denied);
        }
        let mut devices = BTreeMap::new();
        let mut profiles = BTreeSet::new();
        for member in &members {
            let (id, _) = member.lookup(&base)?;
            if member.until < 0
                || member.until > now() + 7 * 86400
                || member.sources.is_empty()
                || !member
                    .sources
                    .iter()
                    .all(|s| matches!(s.as_str(), "systemd" | "docker" | "compose"))
                || !profiles.insert(&member.profile)
                || devices.insert(id, member.clone()).is_some()
            {
                return Err(Fault::Denied);
            }
        }
        let workspace = Workspace::open_members(path, &members, base, true)?;
        access::ensure_grants(&workspace.checks)?;
        Ok(Self {
            workspace,
            devices,
            cache: BTreeMap::new(),
            chat_key: None,
        })
    }

    fn select(&mut self, device: Id) -> Outcome<&Member> {
        let member = self.devices.get(&device).ok_or(Fault::Denied)?;
        let w = &mut self.workspace;
        if device != w.device {
            if let Some(old) = w.cached.take() {
                self.cache.insert(w.device, old);
            }
            w.cached = self.cache.remove(&device);
            w.device = device;
            w.profile.clone_from(&member.profile);
            w.live_node = Some(member.node.clone());
        }
        Ok(member)
    }

    fn receive(&mut self, receipt: &Value, seed: bool) -> Outcome<Value> {
        let (&id, member) = self
            .devices
            .iter()
            .find(|(_, m)| receipt["node"] == m.node)
            .ok_or(Fault::Denied)?;
        let report = &receipt["services"];
        let coverage: BTreeSet<_> = report["coverage"]
            .as_array()
            .ok_or(Fault::Denied)?
            .iter()
            .filter_map(|row| row["source"].as_str().map(String::from))
            .collect();
        if (!seed && !member.active())
            || member.sources != coverage
            || member.profile != report["profile"]
        {
            return Err(Fault::Denied);
        }
        self.select(id)?;
        if seed && self.workspace.snapshot()?.request.is_some() {
            return Err(Fault::Conflict);
        }
        self.workspace.accept(receipt, seed)
    }

    // Group independent directory reads into one round trip. Keep the
    // kernel's per-query policy, audit, pagination and version checks.
    fn directory(&mut self, value: &Value) -> Outcome<Value> {
        let reads: Vec<Query> = serde_json::from_value(value.clone())?;
        if !(1..=8).contains(&reads.len())
            || !reads.iter().all(|q| match q {
                Query::Plane {
                    plane: Plane::Layer(name),
                    limit,
                    ..
                } => {
                    *limit <= 256
                        && matches!(
                            name.as_str(),
                            "hosts" | "computers" | "hardware" | "projects"
                        )
                }
                Query::Details { wiki: false, .. } => true,
                Query::Explore { walk, budget } => {
                    !walk.repeat
                        && walk.steps.len() == 1
                        && budget.scans <= 2048
                        && budget.output <= 128
                }
                _ => false,
            })
        {
            return Err(Fault::Denied);
        }
        let at = self.workspace.live()?;
        let c = ctx("viewer", "view");
        let mut pages = Vec::new();
        let mut bytes = 0;
        for q in reads {
            let page = self.workspace.kernel.query(&c, q)?;
            if page.at != at {
                return Err(Fault::Stale);
            }
            bytes += serde_json::to_vec(&page)?.len();
            if bytes > 3 << 20 {
                return Ok(json!({"separate":true}));
            }
            pages.push(page);
        }
        if self.workspace.live()? != at {
            return Err(Fault::Stale);
        }
        Ok(json!({"pages":pages}))
    }

    fn dispatch(&mut self, input: Value) -> Outcome<Value> {
        // Only the gateway can send an unwrapped request on this private pipe.
        if input == json!({"chat":true}) {
            return self.chat();
        }
        if let Some(access) = input.get("access") {
            return self.access(access.clone());
        }
        if let Some(done) = input.get("mcp_completion") {
            return self.confirm_attempt(done);
        }
        if let Some(digest) = input["mcp_digest"].as_str() {
            return self.mcp(digest, &input["request"]);
        }
        let Some(owner) = input.get("owner") else {
            return self.receive(&input["receipt"], false);
        };
        if owner.get("report").is_some() {
            return Err(Fault::Denied);
        }
        if let Some(reads) = owner.get("directory") {
            if owner.as_object().is_none_or(|o| o.len() != 1) {
                return Err(Fault::Denied);
            }
            return self.directory(reads);
        }
        if owner == "workspace" {
            let at = self.workspace.live()?;
            let mut scans = vec![];
            for id in self.devices.keys().copied().collect::<Vec<_>>() {
                let member = self.select(id)?.clone();
                let sample = self.workspace.snapshot()?;
                let mut scan = sample.summary();
                scan["live"] = json!(true);
                scan["node"] = json!(member.node);
                scan["asking"] = json!(sample.asking);
                scan["status_at"] = json!(sample.observed);
                scan["until"] = json!(member.until);
                scans.push(scan)
            }
            if self.workspace.live()? != at {
                return Err(Fault::Stale);
            }
            return Ok(
                json!({"at":at,"focus":1,"demo":false,"published":true,"inventories":scans}),
            );
        }
        if let Some(body) = owner.get("inventory") {
            if owner.as_object().is_none_or(|o| o.len() != 1) {
                return Err(Fault::Denied);
            }
            let r: Reference = serde_json::from_value(body.clone())?;
            self.select(r.id)?;
            if self.workspace.live()? != r.at {
                return Err(Fault::Stale);
            }
            let scan = self.workspace.snapshot()?;
            let bundles: Vec<_> = scan
                .questions()
                .into_iter()
                .filter(|g| g.len() > 1)
                .collect();
            if self.workspace.live()? != r.at {
                return Err(Fault::Stale);
            }
            return Ok(
                json!({"at":r.at,"device":scan.device,"request":scan.request,
                "observed":scan.observed,"status_at":scan.observed,"last_request":scan.last_request,
                "items":scan.items,"added":scan.added,"bundles":bundles}),
            );
        }
        if let Some(body) = owner.get("catalog") {
            if owner.as_object().is_none_or(|o| o.len() != 1) {
                return Err(Fault::Denied);
            }
            let q = catalog::Lookup::parse(body)?;
            self.select(q.device)?;
            return self.workspace.lookup(q, "viewer");
        }
        if let Some(action) = owner.get("service") {
            let req: ActionRequest = serde_json::from_value(action.clone())?;
            let member = self.select(req.device)?;
            if req.op == "inspect" {
                if !member.active() {
                    return Err(Fault::Denied);
                }
                let node = member.node.clone();
                self.workspace.check(&req)?;
                return Ok(json!({"collect":true,"node":node}));
            }
        }
        self.workspace.call(owner.clone())
    }
}

pub(super) fn serve(seed: bool, config: &str, dir: &str) -> Result<(), Box<dyn std::error::Error>> {
    let members: Vec<Member> = serde_json::from_slice(&std::fs::read(config)?)?;
    let base = serde_json::from_slice(&std::fs::read("project.json")?)?;
    let mut fleet = Fleet::open(&Path::new(dir).join("services.sqlite"), members, base, seed)?;
    if seed {
        // Only the administrator's offline installer can invoke this mode,
        // with a new private database and one dated reading per device.
        let records: Vec<Value> = serde_json::from_reader(io::stdin().take(4 << 20))?;
        if records.len() != fleet.devices.len() {
            return Err("incomplete initial receipts".into());
        }
        for r in records {
            let result = fleet.receive(&r, true)?;
            if result["complete"] != true {
                return Err("incomplete initial coverage".into());
            }
            println!("{}", json!({"node":r["node"],"result":result}));
        }
        return Ok(());
    }
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.len() > 524288 {
            return Err("input too large".into());
        }
        let result = serde_json::from_str(&line)
            .map_err(Fault::from)
            .and_then(|v| fleet.dispatch(v));
        writeln!(out, "{}", response(result))?;
        out.flush()?;
    }
    Ok(())
}
