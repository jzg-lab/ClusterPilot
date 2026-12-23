//! Source-side read service. The only local APIs are queries over a fixed
//! configuration. Window issuance and roster delivery are autonomous.
mod delivery;
mod executor;
mod journal;
mod policy;
pub(crate) mod samples;
use crate::{
    access::{Action, Principal, Rule},
    network::endpoint::{self, Endpoint, ServiceConfig},
    state_io::{Result, bad, decode},
    support::*,
};
use axum::{
    Router,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use delivery::{Plan, Roster};
use journal::{Journal, Key};
use samples::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{net::TcpListener, time::sleep};

// The Go configuration encoder emitted null for uninitialized slices and
// maps. Interpret only those as empty ACLs. A malformed value must still fail.
fn empty_if_null<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Agent {
    token_file: PathBuf,
    expires_unix: Option<i64>,
    #[serde(skip)]
    token: String,
    #[serde(default, deserialize_with = "empty_if_null")]
    nodes: BTreeSet<String>,
    #[serde(default, deserialize_with = "empty_if_null")]
    resource_nodes: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    service_nodes: BTreeMap<String, i64>,
    #[serde(default, deserialize_with = "empty_if_null")]
    project_nodes: BTreeMap<String, BTreeSet<String>>,
}
#[derive(Deserialize, Serialize)]
struct NodeConfig {
    #[serde(flatten)]
    service: ServiceConfig,
    token_file: Option<PathBuf>,
    agent_token_files: Option<BTreeMap<String, PathBuf>>,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    location: String,
}
struct Node {
    endpoint: Endpoint,
    token: Option<String>,
    identities: BTreeMap<String, String>,
    kind: String,
    location: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    listen: SocketAddr,
    audit_file: PathBuf,
    #[serde(default)]
    policy_version: u64,
    #[serde(default)]
    source: String,
    #[serde(default, deserialize_with = "empty_if_null")]
    agents: BTreeMap<String, Agent>,
    #[serde(default, deserialize_with = "empty_if_null")]
    nodes: BTreeMap<String, NodeConfig>,
    inventory_token_file: Option<PathBuf>,
    device_roster: Option<Roster>,
    #[serde(default, deserialize_with = "empty_if_null")]
    read_windows: Vec<Plan>,
    read_window_seed_file: Option<PathBuf>,
}
struct Controller {
    policy: policy::Policy,
    source: String,
    agents: BTreeMap<String, Agent>,
    nodes: BTreeMap<String, Node>,
    inventory_token: Option<String>,
    audit: Mutex<Journal>,
    plans: Vec<Plan>,
}
fn failure(code: u16, err: &str) -> Response {
    respond(code, json!({"error":err,"last_success_at":null}))
}
fn audit_reply(audit: &Mutex<Journal>, mut e: Value, code: u16) -> Response {
    // Keep only the receipt in the controller journal.
    let report = e.as_object_mut().and_then(|row| row.remove("services"));
    if audit.lock().unwrap().record(&mut e).is_err() {
        return respond(
            503,
            json!({"error":"audit_unavailable","request_id":e["request_id"],"last_success_at":null}),
        );
    }
    if code == 200 {
        if let Some(report) = report {
            e["services"] = report;
        }
        if e["action"] == "bootstrap" {
            return respond(200, e);
        }
        return respond(
            200,
            pick(
                &e,
                &[
                    "node",
                    "request_id",
                    "sampled_at",
                    "resources",
                    "services",
                    "hostname",
                    "project",
                    "revision",
                ],
            ),
        );
    }
    let mut err = pick(&e, &["node", "request_id", "failure_phase"]);
    err["error"] = e["result"].clone();
    err["last_success_at"] = e["last_success_at"].clone();
    respond(code, err)
}
async fn listen(addr: SocketAddr) -> Result<TcpListener> {
    if !addr.ip().is_loopback() {
        return Err(bad("local service requires an explicit loopback address"));
    }
    TcpListener::bind(addr).await
}
pub async fn run(args: &[String]) -> Result<()> {
    let [mode, path] = args else {
        return Err(bad(
            "usage: clusterpilot controller|node|executor|read-keygen CONFIG",
        ));
    };
    let path = Path::new(path);
    match mode.as_str() {
        "read-keygen" => delivery::keygen(path),
        "executor" => executor::run(path).await,
        "controller" => Controller::serve(decode(path)?).await,
        _ => Err(bad("unknown mode")),
    }
}
impl Controller {
    async fn serve(mut cfg: Config) -> Result<()> {
        if cfg.source.is_empty() {
            cfg.source = "A".into()
        }
        if !valid_id(&cfg.source) {
            return Err(bad("invalid source"));
        }
        let scope = policy::scope(&cfg)?;
        let mut seen = BTreeSet::new();
        let mut load = |file: &Path| {
            let value = token(file)?;
            if !seen.insert(value.clone()) {
                return Err(bad("non-unique credential"));
            }
            Ok(value)
        };
        let mut nodes = BTreeMap::new();
        for (id, n) in cfg.nodes {
            if !valid_id(&id) || !matches!(n.kind.as_str(), "" | "server" | "desktop" | "laptop") {
                return Err(bad("invalid device"));
            }
            let mut identities = BTreeMap::new();
            let token = match (
                n.token_file.filter(|p| !p.as_os_str().is_empty()),
                n.agent_token_files,
            ) {
                (Some(file), None) if cfg.source == "A" => Some(load(&file)?),
                (None, Some(map)) => {
                    for (name, file) in map {
                        if !cfg.agents.contains_key(&name) {
                            return Err(bad("unknown caller"));
                        }
                        identities.insert(name, load(&file)?);
                    }
                    None
                }
                _ => return Err(bad("expected distinct service identities")),
            };
            let endpoint = Endpoint::register(&cfg.source, &id, n.service)?;
            nodes.insert(
                id,
                Node {
                    endpoint,
                    identities,
                    token,
                    kind: n.kind,
                    location: n.location,
                },
            );
        }
        for (name, agent) in &mut cfg.agents {
            if !valid_id(name) {
                return Err(bad("invalid agent"));
            }
            agent.token = load(&agent.token_file)?;
            for (project, ids) in &agent.project_nodes {
                if !valid_id(project)
                    || ids.is_empty()
                    || ids.iter().any(|id| {
                        name != "management" && nodes.get(id).is_some_and(|n| n.token.is_some())
                    })
                {
                    return Err(bad("invalid project grant"));
                }
            }
            if !agent.service_nodes.is_empty()
                && (cfg.source != "A"
                    || name != "management"
                    || cfg.policy_version == 0
                    || agent
                        .service_nodes
                        .values()
                        .any(|t| *t <= 0 || *t > crate::now() + 7 * 86400))
            {
                return Err(bad("invalid service inventory scope"));
            }
            for id in agent
                .nodes
                .iter()
                .chain(&agent.resource_nodes)
                .chain(agent.service_nodes.keys())
                .chain(agent.project_nodes.values().flatten())
            {
                if !nodes
                    .get(id)
                    .is_some_and(|n| n.token.is_some() || n.identities.contains_key(name))
                {
                    return Err(bad("missing target identity"));
                }
            }
        }
        let inventory_token = cfg
            .inventory_token_file
            .filter(|p| !p.as_os_str().is_empty())
            .as_deref()
            .map(&mut load)
            .transpose()?;
        let signing = cfg
            .read_window_seed_file
            .filter(|p| !p.as_os_str().is_empty())
            .as_deref()
            .map(load)
            .transpose()?;
        Self::validate_delivery(
            &cfg.source,
            &nodes,
            &cfg.read_windows,
            signing.as_deref(),
            cfg.device_roster.as_ref(),
        )?;
        let socket = listen(cfg.listen).await?;
        let audit = Journal::open(&cfg.audit_file)?;
        let policy = policy::Policy::open(
            &cfg.audit_file,
            &cfg.source,
            cfg.policy_version,
            &policy::fingerprint(scope, &nodes, &cfg.agents, inventory_token.as_deref())?,
            audit.index.policy_floor,
        )?;
        let c = Arc::new(Self {
            policy,
            source: cfg.source,
            agents: cfg.agents,
            nodes,
            inventory_token,
            audit: Mutex::new(audit),
            plans: cfg.read_windows,
        });
        c.start_delivery(signing, cfg.device_roster)?;
        axum::serve(socket, Router::new().fallback(Self::handle).with_state(c)).await
    }
    fn identify(&self, h: &HeaderMap) -> Option<&str> {
        self.agents
            .iter()
            .find_map(|(name, a)| authorized(h, &a.token).then_some(name.as_str()))
    }
    fn allows(&self, agent: &str, node: &str, action: Action<'_>) -> bool {
        let Some(a) = self.agents.get(agent) else {
            return false;
        };
        let principal = Principal {
            source: &self.source,
            agent,
        };
        Rule {
            principal,
            node,
            version: self.policy.version,
            expires: a.expires_unix,
        }
        .admits(
            principal,
            node,
            action,
            crate::now(),
            self.policy.version,
            |act| match act {
                Action::Hostname => a.nodes.contains(node),
                Action::Services => a.service_nodes.get(node).is_some_and(|t| *t > crate::now()),
                Action::Capacity => a.resource_nodes.contains(node),
                Action::Revision(p) => a.project_nodes.get(p).is_some_and(|ns| ns.contains(node)),
                _ => false,
            },
        ) && self.nodes[node].endpoint.joined()
    }
    fn key(&self, agent: &str, node: &str, action: Action<'_>) -> Key {
        let binding = self.nodes[node]
            .endpoint
            .identity()
            .unwrap_or(Some("unavailable".into()))
            .unwrap_or_default();
        Key {
            policy_version: self.policy.version,
            source: self.source.clone(),
            agent: agent.into(),
            node: node.into(),
            binding,
            action: action.name().into(),
            project: match action {
                Action::Revision(p) => p.into(),
                _ => String::new(),
            },
        }
    }
    fn locations(&self, agent: &str) -> Vec<Value> {
        let mut rows = vec![];
        if let Some(a) = self.agents.get(agent) {
            for (p, ns) in &a.project_nodes {
                for node in ns {
                    if !self.allows(agent, node, Action::Revision(p)) {
                        continue;
                    }
                    let mut loc = json!({"node":node,"project":p});
                    let key = self.key(agent, node, Action::Revision(p));
                    if let Some(t) = self.audit.lock().unwrap().index.last.get(&key) {
                        loc["last_success_at"] = t.clone()
                    }
                    rows.push(loc)
                }
            }
        }
        rows
    }
    fn inventory(&self) -> Value {
        let locations = self.locations("management");
        let mut rows = vec![];
        for (id, n) in &self.nodes {
            if !n.endpoint.joined() {
                continue;
            }
            let actors = |a| {
                self.agents
                    .keys()
                    .filter(|agent| self.allows(agent, id, a))
                    .collect::<Vec<_>>()
            };
            let mut row = json!({"source":self.source,"id":id,"private_host":n.endpoint.host,"agents":actors(Action::Hostname)});
            if !n.kind.is_empty() {
                row["kind"] = json!(n.kind)
            }
            if !n.location.is_empty() {
                row["location"] = json!(n.location)
            }
            if let Some(ip) = n.endpoint.address() {
                row["private_ip"] = json!(ip)
            }
            let resources = actors(Action::Capacity);
            if !resources.is_empty() {
                row["resource_agents"] = json!(resources)
            }
            let projects: Vec<_> = locations.iter().filter(|p| p["node"] == *id).collect();
            if !projects.is_empty() {
                row["projects"] = json!(projects)
            }
            let windows = self.reports(id);
            if !windows.is_empty() {
                row["read_windows"] = json!(windows)
            }
            let host = self.key("", id, Action::Hostname);
            let capacity = self.key("management", id, Action::Capacity);
            let audit = self.audit.lock().unwrap();
            if self.policy.version == 0
                || row["agents"]
                    .as_array()
                    .is_some_and(|actors| !actors.is_empty())
            {
                if let Some(v) = audit.index.latest.get(&host)
                    && (self.policy.version == 0
                        || row["agents"]
                            .as_array()
                            .is_some_and(|actors| actors.contains(&v["agent"])))
                {
                    row["latest"] = v.clone()
                }
                if let Some(v) = audit.index.last.get(&host)
                    && (self.policy.version == 0 || row["latest"]["sampled_at"] == *v)
                {
                    row["last_success"] = v.clone()
                }
            }
            if resources.iter().any(|s| s.as_str() == "management")
                && let Some(v) = audit.index.latest.get(&capacity)
            {
                row["capacity"] = v.clone()
            }
            rows.push(row)
        }
        json!(rows)
    }
    async fn read(&self, name: &str, target: &str, act: Action<'_>) -> Response {
        let Ok(id) = nonce() else {
            return failure(503, "request_id_unavailable");
        };
        let mut e = json!({"action":act.name(),"source":self.source,"request_id":id,"result":"unauthenticated"});
        if self.policy.version > 0 {
            e["source_policy_version"] = json!(self.policy.version);
        }
        if !target.is_empty() {
            e["node"] = json!(target)
        }
        if let Action::Revision(p) = act {
            e["project"] = json!(p)
        }
        if name.is_empty() {
            return audit_reply(&self.audit, e, 401);
        }
        e["agent"] = json!(name);
        e["result"] = json!("forbidden");
        let target = if let Action::Revision(p) = act
            && target.is_empty()
        {
            let nodes = self.agents[name]
                .project_nodes
                .get(p)
                .into_iter()
                .flatten()
                .filter(|n| self.allows(name, n, act))
                .collect::<Vec<_>>();
            if nodes.len() > 1 {
                e["result"] = json!("project_node_required");
                return audit_reply(&self.audit, e, 409);
            }
            let Some(n) = nodes.first() else {
                return audit_reply(&self.audit, e, 403);
            };
            e["node"] = json!(n);
            n.as_str()
        } else {
            target
        };
        if !self.allows(name, target, act) {
            return audit_reply(&self.audit, e, 403);
        }
        let n = &self.nodes[target];
        let Ok(binding) = n.endpoint.identity() else {
            return audit_reply(&self.audit, e, 403);
        };
        if let Some(b) = &binding {
            e["binding"] = json!(b)
        }
        let Some(token) = n.token.as_ref().or_else(|| n.identities.get(name)) else {
            return audit_reply(&self.audit, e, 403);
        };
        let path = match act {
            Action::Revision(p) => format!("/v1/projects/{p}/revision"),
            _ => format!("/v1/{}", act.name()),
        };
        let mut expires = self.agents[name].expires_unix;
        if act == Action::Services {
            expires = Some(self.agents[name].service_nodes[target].min(expires.unwrap_or(i64::MAX)))
        }
        let deadline = (millis() + 8000).min(expires.map_or(i64::MAX, |t| t.saturating_mul(1000)));
        e["deadline_ms"] = json!(deadline);
        let result = n.endpoint.request(&path, &id, token, deadline, None).await;
        let code = if self.policy.check_time().is_err() {
            set(&mut e, 503, "clock_uncertain", "authorization")
        } else if expires.is_some_and(|end| crate::now() >= end) {
            set(&mut e, 403, "forbidden", "authorization")
        } else if n.endpoint.identity().ok() != Some(binding) {
            set(&mut e, 502, "node_identity_error", "membership")
        } else {
            process(&mut e, result)
        };
        audit_reply(&self.audit, e, code)
    }
    async fn handle(State(c): State<Arc<Self>>, r: Request) -> Response {
        if r.method() != "GET" {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
        let h = r.headers();
        let name = c.identify(h).unwrap_or_default();
        if (!name.is_empty()
            || c.inventory_token
                .as_deref()
                .is_some_and(|t| authorized(h, t)))
            && c.policy.check_time().is_err()
        {
            return failure(503, "clock_uncertain");
        }
        let q = r.uri().query().unwrap_or_default();
        let parts = r.uri().path().split('/').collect::<Vec<_>>();
        let pending = || failure(401, "unauthenticated");
        match parts.as_slice() {
            ["", "v1", "inventory"] if c.inventory_token.is_some() => {
                if authorized(h, c.inventory_token.as_ref().unwrap()) {
                    respond(200, c.inventory())
                } else {
                    pending()
                }
            }
            [
                "",
                "v1",
                "nodes",
                target,
                action @ ("hostname" | "resources" | "services"),
            ] => {
                if !valid_id(target) {
                    return failure(400, "invalid_node_id");
                }
                c.read(name, target, Action::read(action, None).unwrap())
                    .await
            }
            ["", "v1", "projects", p, "revision"] => {
                if !valid_id(p) || !q.is_empty() {
                    return failure(400, "invalid_project_request");
                }
                c.read(name, "", Action::Revision(p)).await
            }
            [
                "",
                "v1",
                "nodes",
                node,
                "projects",
                p,
                op @ ("revision" | "history"),
            ] => {
                if !valid_id(node) || !valid_id(p) || !q.is_empty() {
                    return failure(400, "invalid_project_request");
                }
                let act = Action::Revision(p);
                if *op == "revision" {
                    return c.read(name, node, act).await;
                }
                if name.is_empty() {
                    return pending();
                }
                if !c.allows(name, node, act) {
                    return failure(403, "forbidden");
                }
                let mut body =
                    json!({"source":c.source,"agent":name,"project":p,"node":node,"rows":[]});
                let key = c.key(name, node, act);
                if let Some(hist) = c.audit.lock().unwrap().index.projects.get(&key) {
                    body["rows"] = json!(hist.rows.iter().rev().collect::<Vec<_>>());
                    if let Some(last) = &hist.success {
                        body["last_success"] = last.clone()
                    }
                }
                respond(200, body)
            }
            ["", "v1", "projects"] if !q.is_empty() => failure(400, "invalid_project_request"),
            ["", "v1", "nodes" | "projects" | "candidates"] if name.is_empty() => pending(),
            ["", "v1", "nodes"] => {
                let a = &c.agents[name];
                let nodes = a
                    .nodes
                    .iter()
                    .filter(|n| c.allows(name, n, Action::Hostname))
                    .collect::<Vec<_>>();
                let resources = a
                    .resource_nodes
                    .iter()
                    .filter(|n| c.allows(name, n, Action::Capacity))
                    .collect::<Vec<_>>();
                let mut body = json!({"agent":name,"nodes":nodes});
                if !resources.is_empty() {
                    body["resource_nodes"] = json!(resources)
                }
                respond(200, body)
            }
            ["", "v1", "projects"] => respond(
                200,
                json!({"source":c.source,"agent":name,"projects":c.locations(name)}),
            ),
            ["", "v1", "candidates"] => {
                let Some(spec) = Requirements::parse(q) else {
                    return failure(400, "invalid_requirements");
                };
                let mut rows = vec![];
                for id in &c.agents[name].resource_nodes {
                    if !c.allows(name, id, Action::Capacity) {
                        continue;
                    }
                    let key = c.key(name, id, Action::Capacity);
                    rows.push(spec.assess(id, c.audit.lock().unwrap().index.latest.get(&key)))
                }
                rows.sort_by_key(|r| {
                    std::cmp::Reverse((
                        r["reason"] == "fits",
                        if r["reason"] == "fits" {
                            r["resources"]["memory_available_bytes"].as_u64()
                        } else {
                            None
                        },
                    ))
                });
                respond(200, json!({"source":c.source,"agent":name,"nodes":rows}))
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }
}
