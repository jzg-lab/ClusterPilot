//! Owner-only registration and grant commands for one isolated project.
//! No checkout path, workspace secret or grant mutator crosses the tool API.
use super::*;
use clusterpilot_node::support::{hex, random, sha, valid_id};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;

pub const PROJECT: Id = 1;
pub const HOST: Id = 21;
pub const ORIGIN: Id = 22;
pub const RELAY: Id = 23;
pub const OWNER: Id = 31;
pub const TEAM: Id = 32;
pub const DATABASE: Id = 40;
pub const MAINTAINER: Id = 51;
pub const BUILDER: Id = 52;
pub const FIRST_COPY: Id = 101;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub project: String,
    pub dependency: String,
    pub host: String,
    pub relay: String,
    pub relay_builds: Option<bool>,
    pub copies: Vec<Checkout>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkout {
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub release: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Slot {
    pub name: String,
    pub registration: Registration,
}
impl Slot {
    pub fn facts(&self) -> [Fact; 3] {
        let id = self.registration.replica;
        [
            Fact::object(id, Class::Entity("replica".into()), &self.name),
            Fact::link(id * 2, PROJECT, Kind::HasCopy, id),
            Fact::link(id * 2 + 1, id, Kind::HostedOn, HOST),
        ]
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Catalog {
    pub project: String,
    pub dependency: Option<String>,
    pub host: String,
    pub relay: Option<String>,
    pub relay_builds: Option<bool>,
    /// Absent in workspaces created before ordered builder observations.
    #[serde(default = "first_version")]
    pub builder_version: i64,
    #[serde(default)]
    pub builder_changed_at: Option<i64>,
    pub slots: Vec<Slot>,
    pub release: Option<Id>,
    /// A role can move away and back without changing either checkout.
    #[serde(default = "first_version")]
    pub release_version: i64,
}
fn first_version() -> i64 {
    1
}
impl Catalog {
    pub fn release_at(&self) -> Option<(Id, i64)> {
        self.release.map(|id| (id, self.release_version))
    }
    pub fn slot(&self, id: Id) -> Outcome<&Slot> {
        self.slots
            .iter()
            .find(|s| s.registration.replica == id)
            .ok_or(Fault::Denied)
    }
    // A local checkout has no release role. Never infer one from its position.
    pub fn local(&self) -> bool {
        self.release.is_none()
    }
    pub fn target(&self, fixed: Option<Id>) -> Outcome<&Slot> {
        self.slot(fixed.or(self.release).ok_or(Fault::Denied)?)
    }
    fn generation(&self) -> Outcome<u64> {
        // Every registered checkout in this pilot belongs to the same host.
        Ok(self
            .slots
            .first()
            .ok_or(Fault::Denied)?
            .registration
            .generation)
    }
    pub fn initial_graph(&self, k: &mut Kernel) -> Outcome<()> {
        let mut facts = vec![
            Fact::object(PROJECT, Class::Entity("project".into()), &self.project),
            Fact::object(HOST, Class::Entity("device".into()), &self.host),
            Fact::object(ORIGIN, Class::Entity("service".into()), "本机资源中枢"),
        ];
        let mut code = Vec::new();
        for slot in &self.slots {
            facts.extend(slot.facts());
            code.push(slot.registration.replica);
        }
        let mut hosts = vec![HOST, ORIGIN];
        let mut layers = vec![("projects", "项目", vec![], vec![PROJECT])];
        if !self.local() {
            let relay = self.relay.as_deref().ok_or(Fault::Invalid("relay"))?;
            let dependency = self
                .dependency
                .as_deref()
                .ok_or(Fault::Invalid("dependency"))?;
            facts.extend([
                Fact::object(RELAY, Class::Entity("device".into()), relay),
                Fact::object(OWNER, Class::Entity("person".into()), "本人"),
                Fact::object(TEAM, Class::Group, "运维团队"),
                Fact::object(DATABASE, Class::Entity("database".into()), dependency),
                Fact::object(41, Class::Concept, "版本库"),
                Fact::object(42, Class::Concept, "设备"),
                Fact::link(1, ORIGIN, Kind::Relay, RELAY),
                Fact::link(2, RELAY, Kind::Relay, HOST),
                Fact::link(3, HOST, Kind::ConceptOf, 42),
                Fact::link(4, RELAY, Kind::ConceptOf, 42),
                Fact::link(MAINTAINER, TEAM, Kind::Owner, HOST),
            ]);
            for (index, id) in code.iter().copied().enumerate() {
                facts.push(Fact::link(1000 + index as Id, id, Kind::ConceptOf, 41));
                facts.push(Fact::link(2000 + index as Id, id, Kind::Requires, DATABASE));
            }
            hosts.insert(1, RELAY);
            code.push(DATABASE);
        }
        layers.push(("copies", "代码与数据", vec!["projects".to_string()], code));
        layers.push(("hosts", "设备", vec!["copies".to_string()], hosts));
        if !self.local() {
            layers.push(("people", "维护分工", vec![], vec![OWNER, TEAM]));
        }
        for (id, name, parents, members) in layers {
            facts.push(Fact::Level {
                level: Level {
                    id: id.into(),
                    name: name.into(),
                    description: String::new(),
                    parents,
                    order: 0,
                },
            });
            for object in members {
                facts.push(Fact::Layer {
                    object,
                    layer: id.into(),
                });
            }
        }
        let actor = ctx("registry", "pilot-inventory", now());
        k.apply(
            &actor,
            &Batch {
                at: k.stamp(&actor)?,
                evidence: if self.local() {
                    "所有者登记 · 本机 Git 工作树"
                } else {
                    "所有者登记 · 本地隔离项目"
                }
                .into(),
                changes: facts.into_iter().map(Edit::Put).collect(),
            },
        )?;
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    View,
    Learn,
    Recall,
    RecallRelease,
    RecallCopy(Id),
    Release,
    Copy(Id),
    Maintain,
    Builder,
    Page,
}
impl Scope {
    pub fn parse(input: &str) -> Outcome<Self> {
        Ok(match input {
            "view" => Self::View,
            "learn" => Self::Learn,
            "recall" => Self::Recall,
            "recall+release" => Self::RecallRelease,
            s if s.starts_with("recall+copy-") => Self::RecallCopy(
                s["recall+copy-".len()..]
                    .parse()
                    .map_err(|_| Fault::Invalid("scope"))?,
            ),
            "release" => Self::Release,
            "maintain" => Self::Maintain,
            "builder" => Self::Builder,
            _ => Self::Copy(
                input
                    .strip_prefix("copy-")
                    .and_then(|s| s.parse().ok())
                    .ok_or(Fault::Invalid("scope"))?,
            ),
        })
    }
    pub fn knowledge(&self) -> bool {
        matches!(
            self,
            Self::Learn | Self::Recall | Self::RecallRelease | Self::RecallCopy(_)
        )
    }
    /// Knowledge access alone never changes the set of permitted targets.
    pub fn resource(&self) -> Self {
        match self {
            Self::RecallRelease => Self::Release,
            Self::RecallCopy(id) => Self::Copy(*id),
            Self::Learn | Self::Recall => Self::View,
            scope => scope.clone(),
        }
    }
    pub fn can_read(&self) -> bool {
        matches!(self.resource(), Self::Release | Self::Copy(_) | Self::Page)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Grant {
    pub actor: String,
    pub scope: Scope,
    pub version: i64,
    pub until: i64,
    pub granted: Vec<String>,
    #[serde(default)]
    pub generation: u64,
}
impl Grant {
    pub fn includes(&self, r: &Registration) -> bool {
        self.generation == r.generation && self.granted.contains(&r.service_key)
    }
    pub fn permits(&self, requested: Option<Id>) -> bool {
        match (self.scope.resource(), requested) {
            (Scope::Release, None) | (Scope::Page, _) => true,
            (Scope::Copy(allowed), Some(asked)) => allowed == asked,
            _ => false,
        }
    }
}
fn io_fault(_: std::io::Error) -> Fault {
    Fault::Invalid("local storage unavailable")
}
pub fn db(dir: &Path) -> Outcome<Connection> {
    let db =
        Connection::open_with_flags(dir.join("target.sqlite"), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    Ok(db)
}
pub fn catalog(db: &Connection) -> Outcome<Catalog> {
    let raw: String = db.query_row("SELECT body FROM registry WHERE id=1", [], |r| r.get(0))?;
    Ok(serde_json::from_str(&raw)?)
}
fn identity(path: &Path) -> Outcome<String> {
    if !projects::absolute(path) {
        return Err(Fault::Invalid("absolute checkout required"));
    }
    let fs = fs::symlink_metadata(path).map_err(io_fault)?;
    let git = fs::symlink_metadata(path.join(".git")).map_err(io_fault)?;
    if !fs.is_dir() || !git.is_dir() {
        return Err(Fault::Invalid("registered directory changed"));
    }
    Ok(format!(
        "{}:{}:{}:{}",
        fs.dev(),
        fs.ino(),
        git.dev(),
        git.ino()
    ))
}
pub fn checkout(db: &Connection, id: Id) -> Outcome<PathBuf> {
    let (file, expected): (String, String) = db.query_row(
        "SELECT path,identity FROM checkouts WHERE id=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let path = PathBuf::from(file);
    if identity(&path)? != expected {
        return Err(Fault::Stale);
    }
    Ok(path)
}
fn add(db: &Connection, c: &mut Catalog, copy: Checkout) -> Outcome<()> {
    if c.slots.len() >= 32
        || copy.name.trim().is_empty()
        || copy.name.len() > 128
        || copy.name.chars().any(char::is_control)
        || c.slots.iter().any(|s| s.name == copy.name)
        || (copy.release && c.release.is_some())
    {
        return Err(Fault::Invalid("registration"));
    }
    let path = copy.path;
    let fingerprint = identity(&path)?;
    // Validate the registered directory, but do not read HEAD on enrollment.
    if path.canonicalize().map_err(io_fault)? != path {
        return Err(Fault::Invalid("canonical checkout required"));
    }
    let id = FIRST_COPY + c.slots.len() as Id;
    db.execute(
        "INSERT INTO checkouts VALUES(?,?,?)",
        params![
            id,
            path.to_str().ok_or(Fault::Invalid("checkout"))?,
            fingerprint
        ],
    )?;
    c.slots.push(Slot {
        name: copy.name,
        registration: Registration {
            project: PROJECT,
            replica: id,
            host: HOST,
            node: "local-target".into(),
            generation: c.slots.first().map_or(1, |s| s.registration.generation),
            version: 1,
            service_key: format!("checkout-{id}"),
            until: i64::MAX,
        },
    });
    if copy.release {
        c.release = Some(id);
    }
    Ok(())
}
pub fn init(dir: &Path, input: Manifest) -> Result<(), Box<dyn std::error::Error>> {
    if input.copies.len() < 2 || input.copies.iter().filter(|r| r.release).count() != 1 {
        return Err("register at least two different checkouts and exactly one release".into());
    }
    let c = Catalog {
        project: input.project,
        dependency: Some(input.dependency),
        host: input.host,
        relay: Some(input.relay),
        relay_builds: input.relay_builds,
        builder_version: first_version(),
        builder_changed_at: Some(now()),
        slots: vec![],
        release: None,
        release_version: first_version(),
    };
    create(dir, c, input.copies)
}

/// Bind one explicitly chosen working tree. Reopening must never silently
/// switch repositories or reuse the demo's grants and task history.
pub fn local(dir: &Path, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    if !projects::absolute(path) || path.canonicalize()? != path {
        return Err("canonical absolute checkout required".into());
    }
    identity(path)?;
    if dir.try_exists()? {
        if fs::read_to_string(dir.join("pilot.kind"))? != "resource-pilot-v1\n" {
            return Err("not a pilot workspace".into());
        }
        let db = db(dir)?;
        let c = catalog(&db)?;
        if !c.local() || c.slots.len() != 1 || checkout(&db, FIRST_COPY)? != path {
            return Err("workspace belongs to a different registration".into());
        }
        return Ok(());
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("invalid checkout name")?;
    if name.trim().is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
        return Err("invalid checkout name".into());
    }
    let c = Catalog {
        project: name.into(),
        host: if cfg!(target_os = "macos") {
            "本机 Mac"
        } else {
            "本机"
        }
        .into(),
        dependency: None,
        relay: None,
        relay_builds: None,
        builder_version: first_version(),
        builder_changed_at: None,
        slots: vec![],
        release: None,
        release_version: first_version(),
    };
    create(
        dir,
        c,
        vec![Checkout {
            name: "本机工作树".into(),
            path: path.to_owned(),
            release: false,
        }],
    )
}

fn create(
    dir: &Path,
    mut c: Catalog,
    copies: Vec<Checkout>,
) -> Result<(), Box<dyn std::error::Error>> {
    fs::DirBuilder::new().mode(0o700).create(dir)?;
    let mut db = Connection::open(dir.join("target.sqlite"))?;
    let tx = db.transaction()?;
    tx.execute_batch("
      CREATE TABLE registry(id INTEGER PRIMARY KEY CHECK(id=1),body TEXT NOT NULL) STRICT;
      CREATE TABLE checkouts(id INTEGER PRIMARY KEY,path TEXT UNIQUE NOT NULL,identity TEXT UNIQUE NOT NULL) STRICT;
      CREATE TABLE grants(actor TEXT PRIMARY KEY,digest TEXT UNIQUE NOT NULL,body TEXT NOT NULL) STRICT;
      CREATE TABLE receipts(request TEXT PRIMARY KEY,actor TEXT NOT NULL,body TEXT NOT NULL) STRICT;
    ")?;
    for checkout in copies {
        add(&tx, &mut c, checkout)?;
    }
    tx.execute(
        "INSERT INTO registry VALUES(1,?)",
        [serde_json::to_string(&c)?],
    )?;
    tx.commit()?;
    let mut k = Kernel::open(dir.join("graph.sqlite"))?;
    for name in ["editor", "reviewer", "registry", "viewer"] {
        k.install(&policy(name))?;
    }
    c.initial_graph(&mut k)?;
    k.checkpoint()?;
    fs::write(dir.join("workspace.kind"), "local-cognition-v1\n")?;
    fs::write(dir.join("pilot.kind"), "resource-pilot-v1\n")?;
    Ok(())
}

pub fn authenticate(db: &Connection, key: &str, time: i64) -> Outcome<Grant> {
    let raw: String = db
        .query_row(
            "SELECT body FROM grants WHERE digest=?",
            [sha(key.as_bytes())],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(Fault::Denied)?;
    let g: Grant = serde_json::from_str(&raw)?;
    if g.until <= time {
        return Err(Fault::Denied);
    }
    Ok(g)
}
pub fn issue(
    dir: &Path,
    k: &mut Kernel,
    actor: &str,
    scope: Scope,
    ttl: i64,
    parent: Option<&Grant>,
) -> Outcome<(Grant, String)> {
    if !valid_id(actor) || !actor.starts_with("agent-") || !(1..=86400).contains(&ttl) {
        return Err(Fault::Invalid("agent or lifetime"));
    }
    let mut db = db(dir)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let c = catalog(&tx)?;
    let stamp = now();
    if c.local()
        && matches!(
            scope.resource(),
            Scope::Release | Scope::Maintain | Scope::Builder
        )
    {
        return Err(Fault::Denied);
    }
    if let Some(owner) = parent {
        if owner.scope != Scope::Page
            || !matches!(scope, Scope::View | Scope::Copy(_) | Scope::Release)
            || owner.until < stamp + ttl
            || owner.generation != c.generation()?
        {
            return Err(Fault::Stale);
        }
        let current: String = tx
            .query_row(
                "SELECT body FROM grants WHERE actor=?",
                [&owner.actor],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Fault::Denied)?;
        if serde_json::from_str::<Grant>(&current)? != *owner {
            return Err(Fault::Denied);
        }
    }
    let mut p = policy(actor);
    p.issued = stamp;
    p.until = stamp + ttl;
    p.write = !c.local() && matches!(scope, Scope::Maintain | Scope::Builder | Scope::Page);
    p.wiki = scope.knowledge();
    p.evidence = false;
    p.fields = (!scope.knowledge()).then(Default::default);
    // Context identity is assigned here. No tool accepts arbitrary graph edits.
    p.editable = match scope {
        Scope::Maintain | Scope::Page => Some([Key::Link(MAINTAINER)].into()),
        Scope::Builder => Some([Key::Link(BUILDER)].into()),
        _ => Some(Default::default()),
    };
    if scope == Scope::Builder {
        p.relations = Some([BUILDER].into());
        p.objects = Some([PROJECT, RELAY].into());
    }
    if let Scope::Copy(id) = scope.resource() {
        c.slot(id)?;
    }
    // A newly registered copy must neither expand the running page's
    // authority nor disable access to copies already authorized by it.
    let granted: Vec<_> = c
        .slots
        .iter()
        .filter(|s| parent.is_none_or(|g| g.includes(&s.registration)))
        .filter(|s| match scope.resource() {
            Scope::Release | Scope::Page => true,
            Scope::Copy(id) => s.registration.replica == id,
            _ => false,
        })
        .map(|s| s.registration.service_key.clone())
        .collect();
    if scope.can_read() && granted.is_empty() {
        return Err(Fault::Denied);
    }
    let key = hex(&random::<32>().map_err(|_| Fault::Invalid("randomness"))?);
    let grant = Grant {
        actor: actor.into(),
        scope,
        version: p.version,
        until: p.until,
        granted,
        generation: c.generation()?,
    };
    tx.execute(
        "INSERT INTO grants VALUES(?,?,?)",
        params![actor, sha(key.as_bytes()), serde_json::to_string(&grant)?],
    )?;
    if grant.scope == Scope::Learn {
        k.install_learner(&p)?;
    } else {
        k.install(&p)?;
    }
    if grant.scope == Scope::Builder {
        k.reserve_link(
            &Context {
                subject: actor,
                task: "grant",
                now: stamp,
            },
            &Fact::link(BUILDER, RELAY, Kind::Builds, PROJECT),
        )?;
    }
    tx.commit()?;
    Ok((grant, key))
}
pub fn issue_file(
    dir: &Path,
    k: &mut Kernel,
    label: &str,
    scope: Scope,
    ttl: i64,
    path: &Path,
    parent: Option<&Grant>,
) -> Result<Grant, Box<dyn std::error::Error>> {
    if label.is_empty() || label.starts_with("page-") {
        return Err("choose a distinct non-page agent name".into());
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    let (grant, key) = match issue(dir, k, &format!("agent-{label}"), scope, ttl, parent) {
        Ok(pair) => pair,
        Err(e) => {
            let _ = fs::remove_file(path);
            return Err(e.into());
        }
    };
    if let Err(e) = file.write_all(key.as_bytes()).and_then(|_| file.sync_all()) {
        let _ = revoke(dir, k, &grant.actor);
        let _ = fs::remove_file(path);
        return Err(e.into());
    }
    Ok(grant)
}
pub fn revoke(dir: &Path, k: &mut Kernel, actor: &str) -> Outcome<()> {
    let mut db = db(dir)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.execute("DELETE FROM grants WHERE actor=?", [actor])? != 1 {
        return Err(Fault::Denied);
    }
    let p = Policy::reader(actor, 2, 1, 2, []);
    k.install(&p)?;
    tx.commit()?;
    Ok(())
}
pub enum Change {
    Add(Checkout),
    Switch(Id),
    Turnover(Id),
    Builder(Option<bool>),
}
pub fn change(dir: &Path, change: Change) -> Outcome<Catalog> {
    let mut db = db(dir)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut c = catalog(&tx)?;
    if c.local() {
        return Err(Fault::Denied);
    }
    match change {
        Change::Add(slot) => add(&tx, &mut c, slot)?,
        Change::Switch(id) => {
            c.slot(id)?;
            if c.release != Some(id) {
                c.release_version = c.release_version.checked_add(1).ok_or(Fault::Conflict)?;
                c.release = Some(id);
            }
        }
        Change::Turnover(id) => {
            let host = c.slot(id)?.registration.host;
            for slot in &mut c.slots {
                if slot.registration.host == host {
                    slot.registration.generation += 1;
                }
            }
        }
        Change::Builder(state) => {
            if c.relay_builds != state {
                c.builder_version = c.builder_version.checked_add(1).ok_or(Fault::Conflict)?;
                c.builder_changed_at = Some(now());
                c.relay_builds = state;
            }
        }
    }
    tx.execute(
        "UPDATE registry SET body=? WHERE id=1",
        [serde_json::to_string(&c)?],
    )?;
    tx.commit()?;
    Ok(c)
}
