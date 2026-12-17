//! The owner-only background signer has no HTTP route. A confirmation
//! extends only the locally configured subset. Roster delivery never signs.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    time::Instant,
};
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    node: String,
    version: u64,
    source: String,
    agent: String,
    #[serde(default)]
    read_hostname: bool,
    #[serde(default)]
    read_resources: bool,
    #[serde(default, skip_serializing)]
    withdraw: bool,
}
#[derive(Serialize)]
struct Grant<'a> {
    #[serde(flatten)]
    scope: &'a Plan,
    issued_unix: i64,
    expires_unix: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Roster {
    file: PathBuf,
    recipients: Vec<String>,
}

fn key(seed: &[u8]) -> Result<Ed25519KeyPair> {
    Ed25519KeyPair::from_seed_unchecked(seed).map_err(|_| bad("invalid signing key"))
}
pub(super) fn keygen(path: &Path) -> Result<()> {
    let seed = random::<32>()?;
    let k = key(&seed)?;
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    writeln!(file, "{}", hex(&seed))?;
    file.sync_all()?;
    println!("{}", STANDARD.encode(k.public_key()));
    Ok(())
}
fn roster_file(path: &Path, id: &str) -> Result<(Vec<u8>, Value)> {
    let file = fs::File::open(path)?;
    let st = path.symlink_metadata()?;
    let opened = file.metadata()?;
    if !st.is_file()
        || opened.dev() != st.dev()
        || opened.ino() != st.ino()
        || opened.mode() & 0o022 != 0
        || opened.len() > 65536
    {
        return Err(bad("invalid public roster file"));
    }
    let mut raw = Vec::new();
    file.take(65537).read_to_end(&mut raw)?;
    let msg: Value = serde_json::from_slice(&raw)?;
    let r = &msg["body"]["roster"];
    let issued = r["issued_unix"].as_i64().unwrap_or_default();
    let expires = r["expires_unix"].as_i64().unwrap_or_default();
    let now = crate::now();
    if raw.len() > 65536
        || text(&msg["signature"]).is_empty()
        || r["version"].as_u64().unwrap_or_default() == 0
        || issued <= 0
        || issued > now
        || expires <= now
        || expires - issued > 604800
    {
        return Err(bad("invalid public roster"));
    }
    let receipt =
        json!({"node":id,"version":r["version"],"expires_unix":expires,"sha256":sha(&raw)});
    Ok((raw, receipt))
}
impl Controller {
    pub(super) fn validate_delivery(
        source: &str,
        nodes: &BTreeMap<String, Node>,
        plans: &[Plan],
        seed: Option<&str>,
        roster: Option<&Roster>,
    ) -> Result<()> {
        let known = |id: &str| nodes.get(id).is_some_and(|n| n.token.is_some());
        if (seed.is_some() || roster.is_some()) && source != "A"
            || plans.is_empty() == seed.is_some()
        {
            return Err(bad("invalid confirmation authority"));
        }
        let mut scopes = BTreeSet::new();
        for p in plans {
            if !known(&p.node)
                || !nodes.contains_key(&p.source)
                || p.source == "A"
                || p.source == p.node
                || !valid_id(&p.agent)
                || p.version == 0
                || !(p.read_hostname || p.read_resources)
                || !scopes.insert((&p.node, &p.source, &p.agent))
            {
                return Err(bad("invalid or duplicate read scope"));
            }
        }
        if let Some(r) = &roster {
            let mut seen = BTreeSet::new();
            if !r.file.is_absolute()
                || r.file
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                || !(1..=32).contains(&r.recipients.len())
                || r.recipients
                    .iter()
                    .any(|n| n == "A" || !known(n) || !seen.insert(n))
            {
                return Err(bad("invalid roster destination"));
            }
        }
        Ok(())
    }

    pub(super) fn start_delivery(
        self: &Arc<Self>,
        seed: Option<String>,
        roster: Option<Roster>,
    ) -> Result<()> {
        if let Some(seed) = seed {
            let signer = Arc::new(key(&unhex::<32>(&seed)?)?);
            for plan in self.plans.clone() {
                let (c, s) = (self.clone(), signer.clone());
                tokio::spawn(async move {
                    loop {
                        let ok = c.confirm(&plan, &s).await.unwrap_or(false);
                        sleep(Duration::from_secs(if ok { 900 } else { 60 })).await;
                    }
                });
            }
        }
        if let Some(r) = roster {
            for id in r.recipients {
                let (c, path) = (self.clone(), r.file.clone());
                tokio::spawn(async move {
                    let mut sent = String::new();
                    let mut next = Instant::now();
                    loop {
                        match roster_file(&path, &id) {
                            Ok((raw, want)) if want["sha256"] != sent || Instant::now() >= next => {
                                if c.deliver(&id, raw, &want).await.unwrap_or(false) {
                                    sent = text(&want["sha256"]).into();
                                    next = Instant::now() + Duration::from_secs(900);
                                }
                            }
                            Err(_) => sent.clear(),
                            _ => {}
                        }
                        sleep(Duration::from_secs(30)).await
                    }
                });
            }
        }
        Ok(())
    }
    fn report(&self, p: &Plan) -> Value {
        let scope = json!(p);
        let mut r = self
            .audit
            .lock()
            .unwrap()
            .index
            .windows
            .get(&scope.to_string())
            .cloned()
            .unwrap_or_else(|| json!({"scope":scope,"result":"pending"}));
        if r["withdraw"].as_bool().unwrap_or(false) != p.withdraw {
            r["result"] = json!("pending")
        }
        if p.withdraw {
            r["withdraw"] = json!(true)
        } else {
            r.as_object_mut().unwrap().remove("withdraw");
        }
        r
    }
    pub(super) fn reports(&self, node: &str) -> Vec<Value> {
        self.plans
            .iter()
            .filter(|p| p.node == node && self.nodes[&p.source].endpoint.joined())
            .map(|p| self.report(p))
            .collect()
    }
    async fn confirm(&self, p: &Plan, signer: &Ed25519KeyPair) -> Result<bool> {
        let id = nonce()?;
        let now = crate::now();
        let mut r = self.report(p);
        r["attempt_id"] = json!(id);
        r["attempt_unix"] = json!(now);
        r["result"] = json!("membership_unavailable");
        let n = &self.nodes[&p.node];
        if n.endpoint.joined() && (p.withdraw || self.nodes[&p.source].endpoint.joined()) {
            let g = Grant {
                scope: p,
                issued_unix: now - 2,
                expires_unix: if p.withdraw { 0 } else { now - 2 + 604800 },
            };
            let mut message = b"clusterpilot-read-window-v1\0".to_vec();
            serde_json::to_writer(&mut message, &g)?;
            let signed = json!({"grant":g,"signature":STANDARD.encode(signer.sign(&message))});
            let reply = n
                .endpoint
                .request(
                    "/v1/read-windows",
                    &id,
                    n.token.as_ref().unwrap(),
                    millis() + 8000,
                    Some(serde_json::to_vec(&signed)?),
                )
                .await;
            r["result"] = match reply {
                Err((reason, _)) => json!(reason),
                Ok((200, v))
                    if v["request_id"] == id
                        && v["grant"] == signed["grant"]
                        && text(&v["error"]).is_empty()
                        && v["read_until_unix"].as_i64().is_some_and(|end| {
                            end >= 0 && end <= g.expires_unix && (p.withdraw || end > g.issued_unix)
                        }) =>
                {
                    r["confirmed_id"] = json!(id);
                    r["confirmed_unix"] = json!(g.issued_unix);
                    r["read_until_unix"] = v["read_until_unix"].clone();
                    json!("ok")
                }
                Ok((code, v))
                    if code != 200
                        && v["request_id"] == id
                        && matches!(
                            text(&v["error"]),
                            "read_window_conflict"
                                | "invalid_read_window"
                                | "clock_uncertain"
                                | "read_window_withdrawn"
                                | "request_expired"
                                | "read_window_expired"
                        ) =>
                {
                    v["error"].clone()
                }
                _ => json!("unconfirmed"),
            }
        }
        self.audit.lock().unwrap().record(&mut json!({"source":"A","agent":"controller","node":p.node,"action":"read_window","request_id":id,"result":r["result"],"read_window":r}))?;
        Ok(r["result"] == "ok")
    }
    async fn deliver(&self, node: &str, raw: Vec<u8>, want: &Value) -> Result<bool> {
        let n = &self.nodes[node];
        let id = nonce()?;
        let mut failure_phase = None;
        let result = if !n.endpoint.joined() {
            "membership_unavailable"
        } else {
            match n
                .endpoint
                .request(
                    "/v1/device-roster",
                    &id,
                    n.token.as_ref().unwrap(),
                    millis() + 8000,
                    Some(raw),
                )
                .await
            {
                Err((reason, phase)) => {
                    failure_phase = Some(phase);
                    reason
                }
                Ok((200, v))
                    if v["request_id"] == id
                        && v["roster"] == *want
                        && text(&v["error"]).is_empty()
                        && want["expires_unix"].as_i64().unwrap() > crate::now() =>
                {
                    "ok"
                }
                _ => "unconfirmed",
            }
        };
        let mut event = json!({"source":"A","agent":"controller","node":node,"action":"device_roster","request_id":id,"device_roster":want,"result":result});
        if let Some(phase) = failure_phase {
            event["failure_phase"] = json!(phase);
        }
        self.audit.lock().unwrap().record(&mut event)?;
        Ok(result == "ok")
    }
}
