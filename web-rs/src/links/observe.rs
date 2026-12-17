use super::*;
use crate::mesh::roster::{Local, Mark};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    net::{Ipv4Addr, SocketAddrV4},
    process::Stdio,
};
use tokio::process::Command;
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Observer {
    roster: Mark,
    instance: String,
    portal: u16,
    addresses: Map<String, String>,
    relay_names: Map<String, String>,
    contacts: Map<String, String>,
}
#[derive(Deserialize, PartialEq)]
struct Instance {
    inst_id: String,
    ipv4_addr: String,
    peer_id: u32,
}
#[derive(Clone, Deserialize, Default)]
#[serde(default)]
struct Peer {
    id: String,
    ipv4: String,
    hostname: String,
    cost: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Hop {
    ipv4: String,
    hostname: String,
    path_len: u32,
    next_hop_ipv4: String,
    next_hop_hostname: String,
}
const PREFIX: &str = "clusterpilot/comparison/path/v1\0";
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Observation {
    from: String,
    to: String,
    incarnation: u64,
    roster: Mark,
    observed_at_ms: i64,
    via: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    binding: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    observation: Observation,
    signature: String,
}

pub(super) struct Cli<'a> {
    pub bin: &'a str,
    pub port: u16,
}
impl Cli<'_> {
    async fn run(&self, args: &[&str]) -> io::Result<Vec<u8>> {
        if !Path::new(self.bin).is_absolute() || self.port == 0 {
            return Err(bad());
        }
        let mut child = Command::new(self.bin)
            .args(["-p", &format!("127.0.0.1:{}", self.port), "-o", "json"])
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        timeout(Duration::from_secs(3), async {
            let mut raw = vec![];
            child
                .stdout
                .take()
                .ok_or_else(bad)?
                .take(131073)
                .read_to_end(&mut raw)
                .await?;
            if raw.len() > 131072 || !child.wait().await?.success() {
                return Err(bad());
            }
            Ok(raw)
        })
        .await
        .map_err(|_| bad())?
    }
    async fn query<T: DeserializeOwned>(&self, action: &str) -> io::Result<T> {
        Ok(serde_json::from_slice(&self.run(&[action]).await?)?)
    }
    async fn links(&self, contacts: &Map<String, String>) -> io::Result<Map<String, String>> {
        let rows: Vec<Value> = serde_json::from_slice(&self.run(&["connector", "list"]).await?)?;
        let mut states = contacts
            .keys()
            .map(|k| (k.clone(), "missing".to_owned()))
            .collect::<Map<_, _>>();
        for r in rows {
            let (id, _) = contacts
                .iter()
                .find(|(_, v)| r["url"]["url"] == **v)
                .ok_or_else(bad)?;
            let state = if states[id] != "missing" || !r["status"].is_i64() {
                "unknown"
            } else if r["status"] == 0 {
                "up"
            } else {
                "down"
            };
            states.insert(id.clone(), state.into());
        }
        Ok(states)
    }
}
fn address(s: &str) -> &str {
    s.split('/').next().unwrap_or_default()
}
fn peer_address(s: &str) -> &str {
    if s.split_once('/')
        .is_some_and(|(_, n)| !n.parse::<u8>().is_ok_and(|n| n <= 32))
    {
        return "";
    }
    address(s)
}
impl Observer {
    fn validate(&self, t: &Topology, me: &str) -> io::Result<()> {
        let mut seen = BTreeSet::new();
        if self.instance.is_empty()
            || self.portal == 0
            || !t.members.iter().any(|n| n == me)
            || self.addresses.len() != t.members.len()
        {
            return Err(bad());
        }
        for (id, ip) in &self.addresses {
            if !t.members.contains(id)
                || !ip.parse::<Ipv4Addr>().is_ok_and(|v| v.is_private())
                || !seen.insert(ip)
            {
                return Err(bad());
            }
        }
        let mut contacts = BTreeSet::new();
        let mut count = 0;
        for id in &t.config.contacts {
            if t.config.hosts[id].kind == "relay" {
                count += 1;
                let name = self.relay_names.get(id).ok_or_else(bad)?;
                if name.is_empty() || !seen.insert(name) {
                    return Err(bad());
                }
            }
            if id == me {
                continue;
            }
            let text = self
                .contacts
                .get(id)
                .and_then(|v| v.strip_prefix("tcp://"))
                .ok_or_else(bad)?;
            let a: SocketAddrV4 = text.parse().map_err(|_| bad())?;
            if a.port() == 0
                || a.to_string() != text
                || a.ip().is_unspecified()
                || a.ip().is_link_local()
                || a.ip().is_multicast()
                || a.ip().is_broadcast()
                || !contacts.insert(a)
            {
                return Err(bad());
            }
        }
        if self.relay_names.len() != count || contacts.len() != self.contacts.len() {
            return Err(bad());
        }
        Ok(())
    }
    async fn peers(&self, cli: &Cli<'_>, me: &str) -> io::Result<Map<String, Peer>> {
        let mut peers: Map<String, Peer> = Map::new();
        for r in cli.query::<Vec<Peer>>("peer").await? {
            let id = if r.ipv4.is_empty() && r.cost == "p2p" {
                self.relay_names.iter().find(|(_, n)| **n == r.hostname)
            } else {
                self.addresses
                    .iter()
                    .find(|(_, ip)| *ip == peer_address(&r.ipv4))
            }
            .map(|(id, _)| id);
            if r.cost == "Local" && id.is_none_or(|id| id != me) {
                return Err(bad());
            }
            if let Some(id) = id {
                peers
                    .entry(id.clone())
                    .and_modify(|v| *v = Peer::default())
                    .or_insert(r);
            }
        }
        if peers.get(me).is_none_or(|p| p.cost != "Local") {
            return Err(bad());
        }
        Ok(peers)
    }
    async fn routes(&self, cli: &Cli<'_>, t: &Topology, r: &mut Report, peers: &Map<String, Peer>) {
        let Ok(rows) = cli.query::<Vec<Hop>>("route").await else {
            return;
        };
        if rows.is_empty() {
            return;
        }
        let mut table = Map::new();
        for h in rows {
            let ip = address(&h.ipv4);
            if !ip.is_empty() {
                table
                    .entry(ip.to_owned())
                    .and_modify(|v| *v = Hop::default())
                    .or_insert(h);
            }
        }
        for (id, path) in &mut r.paths {
            let pair = (peers.get(id), table.get(&self.addresses[id]));
            if matches!(pair, (None, None)) {
                *path = "absent".into();
                continue;
            }
            let (Some(p), Some(h)) = pair else { continue };
            if p.hostname.is_empty() || p.hostname != h.hostname {
                continue;
            }
            if p.cost == "p2p" && h.path_len == 1 && h.next_hop_ipv4 == "DIRECT" {
                *path = "direct".into();
                continue;
            }
            if p.cost != "relay(2)" || h.path_len != 2 {
                continue;
            }
            for k in &t.config.contacts {
                if k == id
                    || k == &r.node
                    || r.links[k] != "up"
                    || !peers.get(k).is_some_and(|v| {
                        v.cost == "p2p"
                            && !v.hostname.is_empty()
                            && v.hostname == h.next_hop_hostname
                    })
                {
                    continue;
                }
                let next = address(&h.next_hop_ipv4);
                if self.addresses.get(k).is_some_and(|ip| ip == next)
                    || self.relay_names.contains_key(k) && matches!(next, "" | "-")
                {
                    path.clone_from(k)
                }
            }
        }
    }
    fn binding(&self, p: &Observation, peers: &Map<String, Peer>) -> io::Result<String> {
        if matches!(p.via.as_str(), "absent" | "unknown") {
            return Ok(String::new());
        }
        let mut ids = vec![&p.from, &p.to];
        ids.sort();
        if p.via != "direct" {
            ids.push(&p.via)
        }
        let mut fields = vec!["clusterpilot/comparison/binding/v1", &p.roster.digest];
        for id in ids {
            let v = &peers.get(id).ok_or_else(bad)?.id;
            if !v.parse::<u32>().is_ok_and(|n| n > 0 && n.to_string() == *v) {
                return Err(bad());
            }
            fields.extend([
                id.as_str(),
                self.addresses.get(id).map_or("", String::as_str),
                self.relay_names.get(id).map_or("", String::as_str),
                v,
            ]);
        }
        Ok(hex(&sha(&encode(&fields)?)))
    }
    async fn sample(&self, state: &Local, bin: &str, to: &str) -> io::Result<Observation> {
        let r = &state.current.as_ref().ok_or_else(bad)?.roster;
        let t = Topology::new(r.deployment.clone())?;
        self.validate(&t, &state.node)?;
        if self.roster != r.mark() || state.node == to || !r.report_keys.contains_key(to) {
            return Err(bad());
        }
        let cli = Cli {
            bin,
            port: self.portal,
        };
        let start = now();
        let first: Instance = cli.query("node").await?;
        if first.inst_id != self.instance
            || first.peer_id == 0
            || !first.ipv4_addr.contains('/')
            || peer_address(&first.ipv4_addr) != self.addresses[&state.node]
        {
            return Err(bad());
        }
        let peers = self.peers(&cli, &state.node).await?;
        let mut report = blank(&t, &state.node, t.initial());
        for (id, v) in &mut report.links {
            if peers.get(id).is_some_and(|p| p.cost == "p2p") {
                *v = "up".into()
            }
        }
        self.routes(&cli, &t, &mut report, &peers).await;
        if peers[&state.node].id != first.peer_id.to_string()
            || first != cli.query::<Instance>("node").await?
            || !(start..=start + 20000).contains(&now())
        {
            return Err(bad());
        }
        let mut p = Observation {
            from: state.node.clone(),
            to: to.into(),
            incarnation: state.incarnation,
            roster: self.roster.clone(),
            observed_at_ms: start,
            via: report.paths[to].clone(),
            binding: String::new(),
        };
        p.binding = self.binding(&p, &peers).unwrap_or_default();
        if p.binding.is_empty() && p.via != "absent" {
            p.via = "unknown".into()
        }
        Ok(p)
    }
}
fn blank(t: &Topology, node: &str, policy: Policy) -> Report {
    Report {
        node: node.into(),
        boot: String::new(),
        at_ms: 0,
        policy,
        links: t
            .config
            .contacts
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    if id == node { "self" } else { "unknown" }.into(),
                )
            })
            .collect(),
        paths: t
            .members
            .iter()
            .filter(|id| *id != node)
            .map(|id| (id.clone(), "unknown".into()))
            .collect(),
        admission: String::new(),
    }
}
pub(super) async fn inspect(
    state: &Local,
    key: &Ed25519KeyPair,
    bin: &str,
    to: &str,
    compare: bool,
) -> io::Result<()> {
    let c: Observer = file(Path::new("roster-observer.json"), 65536, true)?;
    let remote: Option<Proof> = if compare { Some(input(2048)?) } else { None };
    let p = c.sample(state, bin, to).await?;
    if let Some(q) = remote {
        let obs = &q.observation;
        let t = now();
        let r = &state.current.as_ref().ok_or_else(bad)?.roster;
        let valid = obs.from == p.to
            && obs.to == p.from
            && obs.roster == p.roster
            && obs.incarnation == r.deployment.hosts[to].incarnation
            && [obs.observed_at_ms, p.observed_at_ms]
                .iter()
                .all(|at| (t - 20000..=t + 5000).contains(at))
            && obs.observed_at_ms.abs_diff(p.observed_at_ms) <= 5000
            && obs.via == p.via
            && obs.binding == p.binding
            && verify(&r.report_keys[to], &q.signature, &message(PREFIX, obs)?);
        output(&serde_json::json!({"from":p.from,"to":p.to,"via":if valid{&p.via}else{"unknown"}}))
    } else {
        let signature = STANDARD.encode(key.sign(&message(PREFIX, &p)?));
        output(&Proof {
            observation: p,
            signature,
        })
    }
}
pub(super) async fn pilot(
    c: &Endpoints,
    cli: &Cli<'_>,
    p: Policy,
    repair: bool,
    physical: bool,
) -> Report {
    let t = Topology::pilot();
    let mut report = blank(&t, &c.role, p.clone());
    let contacts = c.contacts();
    let conf = Observer {
        roster: Mark::default(),
        instance: "pilot".into(),
        portal: cli.port,
        addresses: [
            ("A", "10.247.63.1"),
            ("B", "10.247.63.2"),
            ("C", "10.247.63.3"),
            ("Mac", "10.247.63.10"),
        ]
        .into_iter()
        .map(|(a, b)| (a.into(), b.into()))
        .collect(),
        relay_names: Map::from([("D".into(), "PublicServer_CP-D".into())]),
        contacts: contacts.clone(),
    };
    let Ok(initial) = conf.peers(cli, &c.role).await else {
        return report;
    };
    let mut targets = contacts.clone();
    if physical {
        for (id, port) in [("B", 27461), ("D", 27462)] {
            targets.insert(format!("physical-{id}"), format!("tcp://127.0.0.1:{port}"));
        }
    }
    let Ok(mut states) = cli.links(&targets).await else {
        return report;
    };
    if repair {
        for id in [&p.primary, &p.standby] {
            if initial.get(id).is_some_and(|r| r.id.is_empty()) {
                continue;
            }
            for name in [format!("physical-{id}"), id.clone()] {
                if states.get(&name).is_some_and(|v| v == "missing") {
                    let _ = cli.run(&["connector", "add", &targets[&name]]).await;
                    let Ok(current) = cli.links(&targets).await else {
                        return report;
                    };
                    states = current;
                }
            }
        }
    }
    let Ok(live) = conf.peers(cli, &c.role).await else {
        return report;
    };
    for id in contacts.keys() {
        let mut v = states[id].as_str();
        if physical {
            let other = states[&format!("physical-{id}")].as_str();
            if v == "unknown" || other == "unknown" {
                v = "unknown"
            } else if other == "up" || v == "missing" {
                v = other
            }
        }
        if v == "up" && live.get(id).is_none_or(|p| p.cost != "p2p") {
            v = "unknown"
        }
        report.links.insert(id.clone(), v.into());
    }
    conf.routes(cli, &t, &mut report, &live).await;
    report
}
