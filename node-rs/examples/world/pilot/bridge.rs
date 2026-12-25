//! One server-owned workspace. Reuse the stdio protocol, grant checks,
//! references, target reader, task log and review, including interruption.
use super::*;
use rusqlite::params;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Owner {
    Grants,
    Grant {
        client: String,
        scope: String,
        seconds: i64,
    },
    Revoke {
        id: String,
    },
}

struct Client {
    id: String,
    conn: Connection,
    until: i64,
    calls: BTreeSet<String>,
}
struct Bridge {
    local: bool,
    options: BTreeMap<String, Scope>,
    sessions: BTreeMap<String, Client>,
}

impl Bridge {
    fn close(&mut self, k: &mut Kernel, actor: &str) -> Outcome<()> {
        if let Some(mut client) = self.sessions.remove(actor)
            && let Some(task) = &mut client.conn.session
            && !task.closed
        {
            task.end(k, TaskState::Interrupted)?;
        }
        Ok(())
    }

    fn owner(&mut self, k: &mut Kernel, dir: &Path, input: Owner) -> Outcome<Value> {
        let db = db(dir)?;
        match input {
            Owner::Grants => {
                let cat = catalog(&db)?;
                let mut profiles = vec![];
                for (name, scope) in &self.options {
                    let target = match scope.resource() {
                        Scope::Copy(id) => Some(&cat.slot(id)?.name),
                        _ => None,
                    };
                    let tools: Vec<_> = menu(scope, self.local)
                        .into_iter()
                        .map(|mut v| v["name"].take())
                        .collect();
                    profiles.push(json!({"scope":name,"target":target,"tools":tools}));
                }
                let mut stmt=db.prepare("SELECT w.actor,w.client,w.scope,w.last_used,g.body FROM web_grants w JOIN grants g ON g.actor=w.actor ORDER BY w.rowid DESC")?;
                let mut rows = stmt.query([])?;
                let mut grants = vec![];
                while let Some(row) = rows.next()? {
                    let grant: Grant = serde_json::from_str(&row.get::<_, String>(4)?)?;
                    if grant.until > now() {
                        grants.push(json!({"id":row.get::<_,String>(0)?,"client":row.get::<_,String>(1)?,
                            "scope":row.get::<_,String>(2)?,"last_read":row.get::<_,Option<i64>>(3)?,"expires":grant.until}));
                    }
                }
                Ok(json!({"project":cat.project,"profiles":profiles,"grants":grants}))
            }
            Owner::Grant {
                client,
                scope,
                seconds,
            } => {
                if !matches!(client.as_str(), "Codex" | "Claude Code" | "Orca" | "MCP")
                    || !matches!(seconds, 600 | 3600 | 86400)
                {
                    return Err(Fault::Denied);
                }
                let profile = self.options.get(&scope).ok_or(Fault::Denied)?;
                let count:i64=db.query_row("SELECT COUNT(*) FROM web_grants JOIN grants USING(actor) WHERE json_extract(body,'$.until')>?",[now()],|r|r.get(0))?;
                if count >= 32 {
                    return Err(Fault::Conflict);
                }
                let id = format!("agent-web-{}", nonce().map_err(|_| Fault::Conflict)?);
                let (grant, key) = issue(dir, k, &id, profile.clone(), seconds, None)?;
                if let Err(err) = db.execute(
                    "INSERT INTO web_grants(actor,client,scope) VALUES (?,?,?)",
                    params![id, client, scope],
                ) {
                    revoke(dir, k, &id)?;
                    return Err(err.into());
                }
                Ok(json!({"id":id,"token":key,"expires":grant.until}))
            }
            Owner::Revoke { id } => {
                let web: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM web_grants WHERE actor=?)",
                    [&id],
                    |r| r.get(0),
                )?;
                if !web {
                    return Err(Fault::Denied);
                }
                revoke(dir, k, &id)?;
                self.close(k, &id)?;
                Ok(json!({"revoked":true}))
            }
        }
    }

    fn rpc(&mut self, k: &mut Kernel, dir: &Path, mut packet: Value) -> Outcome<Value> {
        let secret = packet["key"].take();
        let key = secret.as_str().ok_or(Fault::Denied)?;
        let db = db(dir)?;
        let grant = authenticate(&db, key, now())?;
        let enabled: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM web_grants WHERE actor=?)",
            [&grant.actor],
            |r| r.get(0),
        )?;
        if !enabled || !self.options.values().any(|s| s == &grant.scope) {
            return Err(Fault::Denied);
        }
        let sid = packet["session"].as_str().unwrap_or_default();
        let init = packet["request"]["method"] == "initialize";
        let id = &packet["request"]["id"];
        if id.as_str().is_some_and(|s| s.len() > 128) {
            return Err(Fault::Invalid("invalid_request"));
        }
        if init {
            if !sid.is_empty()
                || packet["request"]["jsonrpc"] != "2.0"
                || !(id.is_string() || id.is_i64() || id.is_u64())
                || !packet["request"]["params"]["protocolVersion"].is_string()
            {
                return Err(Fault::Invalid("invalid_request"));
            }
            self.close(k, &grant.actor)?;
            let id = nonce().map_err(|_| Fault::Conflict)?;
            self.sessions.insert(
                grant.actor.clone(),
                Client {
                    id,
                    until: grant.until,
                    calls: BTreeSet::new(),
                    conn: Connection {
                        local: self.local,
                        initialized: false,
                        ready: false,
                        key: key.into(),
                        session: None,
                    },
                },
            );
        }
        let Some(client) = self.sessions.get_mut(&grant.actor) else {
            return Err(Fault::Stale);
        };
        if !init && client.id != sid {
            return Err(Fault::Stale);
        }
        if packet["close"] == true {
            self.close(k, &grant.actor)?;
            return Ok(json!({"closed":true}));
        }
        let request = packet["request"].take();
        if request["method"] == "tools/call"
            && request.get("id").is_some()
            && (client.calls.len() >= 4096 || !client.calls.insert(request["id"].to_string()))
        {
            return Ok(
                json!({"reply":error(&request["id"],-32600,"Duplicate request ID or session limit. Check the task before retrying.")}),
            );
        }
        let calling = request["method"] == "tools/call";
        let result = client.conn.handle(k, dir, request);
        if calling
            && result
                .as_ref()
                .is_some_and(|r| r["result"]["isError"] == false)
        {
            db.execute(
                "UPDATE web_grants SET last_used=? WHERE actor=?",
                params![now(), grant.actor],
            )?;
        }
        authenticate(&db, key, now())?;
        Ok(json!({"reply":result,"session":init.then_some(&client.id)}))
    }

    fn dispatch(&mut self, k: &mut Kernel, dir: &Path, input: Value) -> Outcome<Value> {
        let expired: Vec<_> = self
            .sessions
            .iter()
            .filter(|(_, c)| c.until <= now())
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.close(k, &id)?;
        }
        if let Some(owner) = input.get("access") {
            self.owner(k, dir, serde_json::from_value(owner.clone())?)
        } else {
            self.rpc(k, dir, input)
        }
    }
}

pub fn run(
    k: &mut Kernel,
    dir: &Path,
    scopes: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    let db = db(dir)?;
    let cat = catalog(&db)?;
    if scopes.is_empty() || scopes.len() > 32 {
        return Err("invalid project scope list".into());
    }
    let mut bridge = Bridge {
        local: cat.local(),
        options: BTreeMap::new(),
        sessions: BTreeMap::new(),
    };
    for name in scopes {
        let scope = Scope::parse(name)?;
        match scope.resource() {
            Scope::Copy(id) => {
                cat.slot(id)?;
            }
            Scope::Release | Scope::Maintain | Scope::Builder if cat.local() => {
                return Err("role unavailable for local checkout".into());
            }
            _ => (),
        }
        if bridge.options.insert(name.clone(), scope).is_some() {
            return Err("duplicate scope".into());
        }
    }
    db.execute_batch("CREATE TABLE IF NOT EXISTS web_grants(actor TEXT PRIMARY KEY,client TEXT NOT NULL,scope TEXT NOT NULL,last_used INTEGER) STRICT")?;
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.len() > 131072 {
            return Err("oversize MCP request".into());
        }
        let reply = serde_json::from_str(&line)
            .map_err(Fault::from)
            .and_then(|q| bridge.dispatch(k, dir, q))
            .unwrap_or_else(|e| json!({"error":code(&e)}));
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    for actor in bridge.sessions.keys().cloned().collect::<Vec<_>>() {
        bridge.close(k, &actor)?;
    }
    Ok(())
}
