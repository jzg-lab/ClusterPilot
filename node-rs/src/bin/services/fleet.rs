//! One registered project graph, disjoint device slots, shared project choices.
use super::*;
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
                .any(|e| matches!(e,Fact::Link{source:1,target,until:None,..} if *target==object))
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
    cache: BTreeMap<Id, (Stamp, Snapshot)>,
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
        Ok(Self {
            workspace: Workspace::open_members(path, &members, base, true)?,
            devices,
            cache: BTreeMap::new(),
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

    fn dispatch(&mut self, input: Value) -> Outcome<Value> {
        let Some(owner) = input.get("owner") else {
            return self.receive(&input["receipt"], false);
        };
        if owner.get("report").is_some() {
            return Err(Fault::Denied);
        }
        if owner == "workspace" {
            let at = self.workspace.live()?;
            let mut scans = vec![];
            for id in self.devices.keys().copied().collect::<Vec<_>>() {
                let member = self.select(id)?.clone();
                let sample = self.workspace.snapshot()?;
                let mut scan = serde_json::to_value(&sample)?;
                scan["live"] = json!(true);
                scan["node"] = json!(member.node);
                // Optional owner action, independent of automatic reminders.
                scan["bundles"] = json!(
                    sample
                        .questions()
                        .into_iter()
                        .filter(|ids| ids.len() > 1)
                        .collect::<Vec<_>>()
                );
                scan["status_at"] = json!(sample.observed);
                scan["until"] = json!(member.until);
                scans.push(scan)
            }
            return Ok(
                json!({"at":at,"focus":1,"demo":false,"published":true,"inventories":scans}),
            );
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
