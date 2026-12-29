//! Existing grants are catalog-only. A separately requested action is
//! bound to one device and consumed before dispatch, even across restarts.
use super::*;
use clusterpilot_node::support::{hex, random, sha};
use rusqlite::{OptionalExtension, params};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Grants,
    Grant {
        device: Id,
        client: String,
        seconds: i64,
        services: bool,
        live: Option<String>,
    },
    Revoke {
        id: String,
    },
}

pub(super) fn ensure_grants(db: &rusqlite::Connection) -> Outcome<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS assistant_grant (
        id TEXT PRIMARY KEY, digest TEXT UNIQUE NOT NULL, device INTEGER NOT NULL,
        node TEXT NOT NULL, client TEXT NOT NULL, services INTEGER NOT NULL,
        expires INTEGER NOT NULL, last_read INTEGER);
        CREATE TABLE IF NOT EXISTS assistant_action (
        grant_id TEXT PRIMARY KEY, op TEXT NOT NULL, started INTEGER, receipt TEXT, outcome TEXT)",
    )?;
    Ok(())
}

type LiveAction = (String, Option<i64>, Option<String>, Option<String>);
const ADMIN: &str = "管理员";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    project: String,
    create: bool,
    services: Vec<String>,
}

// Bind a catalog choice to this grant and graph revision without exposing instance IDs.
fn choice(grant: &str, revision: i64, id: Id) -> String {
    sha(format!("{grant}/{revision}/{id}").as_bytes())[..32].to_string()
}

impl Fleet {
    fn assign_project(&mut self, grant: &str, digest: &str, args: Value) -> Outcome<Value> {
        let request: Assignment = serde_json::from_value(args)?;
        if !(1..=6).contains(&request.services.len()) {
            return Err(Fault::Denied);
        }
        let at = self.workspace.live()?;
        let scan = self.workspace.snapshot()?;
        let services: Vec<_> = scan
            .items
            .iter()
            .filter(|r| {
                scan.pending(r) && request.services.contains(&choice(grant, at.revision, r.id))
            })
            .map(|r| r.id)
            .collect();
        if services.len() != request.services.len() {
            return Err(Fault::Stale);
        }
        let existing = scan
            .projects
            .iter()
            .find(|(_, name)| **name == request.project)
            .map(|(id, _)| *id);
        if existing.is_some() == request.create {
            return Err(Fault::Conflict);
        }
        let action = json!({"op":"assign","at":at,"device":scan.device,"request":scan.request,
            "services":services,"projects":existing.into_iter().collect::<Vec<_>>(),
            "new_project":request.create.then_some(&request.project)});
        let result = self
            .workspace
            .run(json!({"service":action}), None, false, Some(grant))?;
        let receipt = result["task"].as_str().ok_or(Fault::Conflict)?;
        let after = self.workspace.snapshot()?;
        let mut confirmed = vec![];
        for row in &after.items {
            if services.contains(&row.id)
                && row.receipt.as_deref() == Some(receipt)
                && let [id] = row.projects.as_slice()
                && after.projects.get(id) == Some(&request.project)
            {
                confirmed.push(json!({"scope":row.reading.scope,"role":row.reading.role}));
            }
        }
        if confirmed.len() != services.len() {
            return Err(Fault::Conflict);
        }
        self.confirm_attempt(&json!({"digest":digest,"receipt":receipt,"outcome":"ok"}))?;
        Ok(
            json!({"node":self.workspace.live_node,"project":request.project,
            "services":confirmed,"request_id":receipt}),
        )
    }
    pub(super) fn access(&mut self, input: Value) -> Outcome<Value> {
        let action: Action = serde_json::from_value(input)?;
        let db = &self.workspace.checks;
        let time = now();
        match action {
            Action::Grants => {
                let mut stmt = db.prepare(
                    "SELECT id,device,node,client,services,expires,last_read,op,started,receipt,outcome
                    FROM assistant_grant LEFT JOIN assistant_action ON grant_id=id
                    WHERE expires>? ORDER BY assistant_grant.rowid DESC",
                )?;
                let grants = stmt
                    .query_map([time], |r| {
                        Ok(json!({
                            "id":r.get::<_,String>(0)?, "device":r.get::<_,Id>(1)?,
                            "node":r.get::<_,String>(2)?, "client":r.get::<_,String>(3)?,
                            "services":r.get::<_,bool>(4)?, "expires":r.get::<_,i64>(5)?,
                            "last_read":r.get::<_,Option<i64>>(6)?,
                            "live":r.get::<_,Option<String>>(7)?,"started":r.get::<_,Option<i64>>(8)?,
                            "receipt":r.get::<_,Option<String>>(9)?,"outcome":r.get::<_,Option<String>>(10)?
                        }))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(json!({"grants":grants}))
            }
            Action::Grant {
                device,
                client,
                seconds,
                services,
                live,
            } => {
                let member = self.devices.get(&device).ok_or(Fault::Denied)?;
                if !matches!(
                    client.as_str(),
                    "Codex" | "Claude Code" | "Orca" | "MCP" | ADMIN
                ) || client == ADMIN && !services
                    || !matches!(seconds, 600 | 3600 | 86400)
                    || match live.as_deref() {
                        None => false,
                        Some("assign_project") => !services,
                        Some("inspect_device") => !services || !member.active(),
                        Some("read_capacity") => member.node == "A",
                        _ => true,
                    }
                {
                    return Err(Fault::Denied);
                }
                let db = db.unchecked_transaction()?;
                db.execute("DELETE FROM assistant_grant WHERE expires<=?", [time])?;
                // The shared conversation has one explicitly authorized device at a time.
                if client == ADMIN {
                    db.execute("DELETE FROM assistant_grant WHERE client=?", [ADMIN])?;
                }
                db.execute("DELETE FROM assistant_action WHERE grant_id NOT IN (SELECT id FROM assistant_grant)",[])?;
                let id = token()?;
                let secret = hex(&random::<32>().map_err(|_| Fault::Conflict)?);
                let expires = time + seconds;
                let count = db.execute(
                    "INSERT INTO assistant_grant
                    (id,digest,device,node,client,services,expires)
                    SELECT ?,?,?,?,?,?,? WHERE (SELECT COUNT(*) FROM assistant_grant)<32",
                    params![
                        id,
                        sha(secret.as_bytes()),
                        device,
                        member.node,
                        client,
                        services,
                        expires
                    ],
                )?;
                if count != 1 {
                    return Err(Fault::Conflict);
                }
                if let Some(op) = live {
                    db.execute(
                        "INSERT INTO assistant_action(grant_id,op) VALUES (?,?)",
                        params![id, op],
                    )?;
                }
                db.commit()?;
                if client == ADMIN {
                    self.chat_key = Some((id.clone(), secret));
                    return Ok(json!({"id":id,"expires":expires}));
                }
                Ok(json!({"id":id,"token":secret,"expires":expires}))
            }
            Action::Revoke { id } => {
                db.execute("DELETE FROM assistant_grant WHERE id=?", [&id])?;
                if self.chat_key.as_ref().is_some_and(|(key, _)| *key == id) {
                    self.chat_key = None;
                }
                Ok(json!({"revoked":true}))
            }
        }
    }

    pub(super) fn chat(&mut self) -> Outcome<Value> {
        let db = &self.workspace.checks;
        let active: Option<(String, String)> = db
            .query_row(
                "SELECT id,node FROM assistant_grant WHERE client=? AND services=1 AND expires>?",
                params![ADMIN, now()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((id, node)) = active else {
            self.chat_key = None;
            return Ok(Value::Null);
        };
        // Reissue after restart without storing plaintext or reviving expired grants.
        if self.chat_key.as_ref().is_none_or(|(key, _)| *key != id) {
            let secret = hex(&random::<32>().map_err(|_| Fault::Conflict)?);
            if db.execute(
                "UPDATE assistant_grant SET digest=? WHERE id=? AND expires>?",
                params![sha(secret.as_bytes()), id, now()],
            )? != 1
            {
                return Err(Fault::Denied);
            }
            self.chat_key = Some((id, secret));
        }
        let secret = self.chat_key.as_ref().ok_or(Fault::Denied)?.1.clone();
        let menu = self.mcp(
            &sha(secret.as_bytes()),
            &json!({"id":1,"jsonrpc":"2.0","method":"tools/list"}),
        )?;
        let tools = menu["result"]["tools"].as_array().ok_or(Fault::Denied)?;
        Ok(json!({"node":node,"token":secret,"tools":tools}))
    }

    pub(super) fn confirm_attempt(&self, completion: &Value) -> Outcome<Value> {
        let outcome = completion["outcome"]
            .as_str()
            .filter(|s| matches!(*s, "ok" | "partial" | "unconfirmed"))
            .ok_or(Fault::Denied)?;
        let receipt = completion["receipt"]
            .as_str()
            .filter(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()));
        if (receipt.is_some()) == (outcome == "unconfirmed") {
            return Err(Fault::Denied);
        }
        let db = &self.workspace.checks;
        let tx = db.unchecked_transaction()?;
        let digest = completion["digest"].as_str().ok_or(Fault::Denied)?;
        let time = now();
        if tx.execute(
            "UPDATE assistant_action SET receipt=?,outcome=? WHERE started IS NOT NULL AND outcome IS NULL
            AND grant_id IN (SELECT id FROM assistant_grant WHERE digest=? AND expires>?)",
            params![receipt, outcome, digest, time],
        )? != 1 {
            return Err(Fault::Denied)
        }
        if receipt.is_some() {
            tx.execute(
                "UPDATE assistant_grant SET last_read=? WHERE digest=?",
                params![time, digest],
            )?;
        }
        tx.commit()?;
        Ok(json!({"recorded":true}))
    }

    pub(super) fn mcp(&mut self, digest: &str, req: &Value) -> Outcome<Value> {
        let grant = self.workspace.checks.query_row(
            "SELECT id,device,node,services,expires,client=?3 FROM assistant_grant WHERE digest=?1 AND expires>?2",
            params![digest,now(),ADMIN], |r| Ok((r.get::<_,String>(0)?,r.get::<_,Id>(1)?,
            r.get::<_,String>(2)?,r.get::<_,bool>(3)?,r.get::<_,i64>(4)?,r.get::<_,bool>(5)?))).optional()?;
        let Some((grant, device, node, services, expires, admin)) = grant else {
            return Err(Fault::Denied);
        };
        if self.devices.get(&device).is_none_or(|m| m.node != node) {
            return Err(Fault::Denied);
        }
        let id = &req["id"];
        let method = req["method"].as_str().unwrap_or_default();
        let params = &req["params"];
        let fail = |code, message| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}});
        if req["jsonrpc"] != "2.0"
            || method.is_empty()
            || req.get("params").is_some() && !params.is_object()
        {
            return Err(Fault::Invalid("rpc"));
        }
        if req.get("id").is_none() && method.starts_with("notifications/") {
            return Ok(Value::Null);
        }
        if !id.is_string() && !id.is_i64() {
            return Err(Fault::Invalid("id"));
        }
        let action: Option<LiveAction> = self
            .workspace
            .checks
            .query_row(
                "SELECT op,started,receipt,outcome FROM assistant_action WHERE grant_id=?",
                [&grant],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let can_assign = services
            && action
                .as_ref()
                .is_some_and(|a| a.0 == "assign_project" && a.1.is_none());
        let result = match method {
            "initialize" => {
                let version = params["protocolVersion"]
                    .as_str()
                    .filter(|v| matches!(*v, "2025-03-26" | "2025-06-18"))
                    .unwrap_or("2025-11-25");
                json!({"protocolVersion":version,"serverInfo":{"name":"ClusterPilot","version":env!("CARGO_PKG_VERSION")},
                    "capabilities":{"tools":{}}})
            }
            "ping" => json!({}),
            "tools/list" => {
                let mut tools = vec![json!({"name":"device_overview",
                    "description":"Read the authorized device's last inventory date, coverage and counts. This is not a live health check.",
                    "inputSchema":{"type":"object","properties":{},"additionalProperties":false},
                    "annotations":{"readOnlyHint":true}})];
                if services {
                    let mut filters = json!({
                        "scope":{"type":"string","description":"部署名，不填设备名。","minLength":1,"maxLength":96},
                        "start":{"type":"integer","description":"翻页时传上次返回的 next。","minimum":0,"maximum":2048}
                    });
                    // The embedded model often guesses a source or confuses a role with the deployment.
                    if !admin {
                        filters["role"] = json!({"type":"string","minLength":1,"maxLength":96});
                        filters["source"] =
                            json!({"type":"string","enum":["systemd","compose","docker"]});
                    }
                    tools.push(json!({"name":"list_services",
                        "description":"查已授权设备上的服务与项目。按部署名查整组仅填 scope。每页最多 12 条，total 为匹配数。未找到不代表不存在。",
                        "inputSchema":{"type":"object","properties":filters,"additionalProperties":false},
                        "annotations":{"readOnlyHint":true}}));
                }
                if let Some((op, started, _, _)) = &action {
                    let empty =
                        json!({"type":"object","properties":{},"additionalProperties":false});
                    if can_assign {
                        tools.push(json!({"name":"assign_project",
                            "description":"仅一次。按用户明确指示，关联同一组尚未归属的服务。先从 list_services 取 choice，逐项核对目标。create 为 true 时新建项目，为 false 时使用已有项目全名。成功返回已读回的服务和回执。不要自动重试。",
                            "inputSchema":{"type":"object","properties":{
                                "project":{"type":"string","minLength":1,"maxLength":60},
                                "create":{"type":"boolean"},
                                "services":{"type":"array","items":{"type":"string","pattern":"^[0-9a-f]{32}$"},"minItems":1,"maxItems":6,"uniqueItems":true}
                            },"required":["project","create","services"],"additionalProperties":false},
                            "annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false}}));
                    } else if started.is_none()
                        && (op == "read_capacity"
                            || op == "inspect_device" && self.devices[&device].active())
                    {
                        let inspect = op == "inspect_device";
                        tools.push(json!({"name":op,"inputSchema":empty,"description":if inspect{
                            "仅一次。请求获准设备立即自检，更新清单。检查 complete 和回执，未确认时不要重试。"
                        }else{"仅一次。读取获准设备当前内存、磁盘和线程数。保留采样时间和回执。"},
                        "annotations":{"readOnlyHint":!inspect,"destructiveHint":false,"idempotentHint":false}}));
                    }
                    tools.push(json!({"name":"action_status","description":"查看本次授权的操作状态和回执，无副作用。没有回执不代表成功。",
                    "inputSchema":empty,"annotations":{"readOnlyHint":true}}));
                }
                json!({"tools":tools})
            }
            "tools/call" => {
                let mut query = json!({"op":"summary","device":device});
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match params["name"].as_str() {
                    Some("device_overview") if args == json!({}) => {}
                    Some("assign_project") if can_assign => {
                        self.select(device)?;
                        let result = match self.assign_project(&grant, digest, args) {
                            Ok(body) => {
                                json!({"content":[{"type":"text","text":body.to_string()}],"isError":false})
                            }
                            Err(_) => {
                                // A validation refusal leaves started NULL. Only a dispatched write can be unconfirmed.
                                let _ = self.confirm_attempt(
                                    &json!({"digest":digest,"outcome":"unconfirmed"}),
                                );
                                json!({"content":[{"type":"text","text":"关联未核实。请查 action_status，未发起时核对最新清单、同组服务和项目全名，已发起时核对回执。勿自动重试。"}],"isError":true})
                            }
                        };
                        return Ok(json!({"jsonrpc":"2.0","id":id,"result":result}));
                    }
                    Some("action_status") if args == json!({}) && action.is_some() => {
                        let (op, started, receipt, outcome) = action.unwrap();
                        let body = json!({"node":node,"action":op,"started":started,"outcome":outcome,"receipt":receipt});
                        return Ok(
                            json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":body.to_string()}],"isError":false}}),
                        );
                    }
                    Some(name @ ("inspect_device" | "read_capacity"))
                        if args == json!({})
                            && action
                                .as_ref()
                                .is_some_and(|a| a.0 == name && a.1.is_none())
                            && (name != "inspect_device" || self.devices[&device].active()) =>
                    {
                        self.workspace.start_action(&grant, name, device)?;
                        return Ok(json!({"action":name,"node":node,"id":id,"expires":expires}));
                    }
                    Some("list_services")
                        if services
                            && args.as_object().is_some_and(|a| {
                                a.iter().all(|(k, v)| match k.as_str() {
                                    "start" => v.as_u64().is_some_and(|i| i <= 2048),
                                    "source" if !admin => {
                                        matches!(v.as_str(), Some("compose" | "docker" | "systemd"))
                                    }
                                    "scope" | "role" if k == "scope" || !admin => {
                                        v.as_str().is_some_and(|s| {
                                            (1..=96).contains(&s.len())
                                                && !s.chars().any(char::is_control)
                                        })
                                    }
                                    _ => false,
                                })
                            }) =>
                    {
                        query["op"] = json!("list");
                        query
                            .as_object_mut()
                            .unwrap()
                            .extend(args.as_object().unwrap().clone());
                    }
                    _ => return Ok(fail(-32602, "Tool or arguments outside grant")),
                }
                self.select(device)?;
                query["at"] = json!(self.workspace.live()?);
                let lookup = catalog::Lookup::parse(&query)?;
                let revision = lookup.at.revision;
                let mut page = self.workspace.lookup(lookup, "viewer")?;
                // Only project names, never evidence, graph IDs or internal request identifiers.
                page.as_object_mut().unwrap().retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "observed"
                            | "current"
                            | "coverage"
                            | "expired"
                            | "scope_note"
                            | "services"
                            | "next"
                            | "total"
                            | "source_covered"
                    )
                });
                page["node"] = json!(node);
                if admin && page.get("services").is_some() {
                    // Leave fleet-wide counts to device_overview so they cannot be mistaken for matches.
                    page.as_object_mut().unwrap().remove("current");
                    page.as_object_mut().unwrap().remove("coverage");
                }
                if let Some(items) = page.get_mut("services").and_then(Value::as_array_mut) {
                    for item in items {
                        if can_assign && item["pending"] == true {
                            let service: Id = serde_json::from_value(item["id"].clone())?;
                            item["choice"] = json!(choice(&grant, revision, service));
                        }
                        item.as_object_mut().unwrap().retain(|k, _| {
                            matches!(
                                k.as_str(),
                                "source"
                                    | "choice"
                                    | "scope"
                                    | "role"
                                    | "instances"
                                    | "running"
                                    | "state"
                                    | "projects"
                                    | "links_truncated"
                            )
                        });
                        for project in item["projects"].as_array_mut().unwrap() {
                            *project = project["name"].take();
                        }
                    }
                }
                if now() >= expires
                    || self.workspace.checks.execute(
                        "UPDATE assistant_grant SET last_read=?1 WHERE id=?2 AND expires>?1",
                        params![now(), grant],
                    )? != 1
                {
                    return Err(Fault::Denied);
                }
                json!({"content":[{"type":"text","text":page.to_string()}],"isError":false})
            }
            _ => return Ok(fail(-32601, "Method not found")),
        };
        Ok(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_is_checked_on_the_next_call_and_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let open = |seed| {
            let mut member = Member::single("B".into(), "demoB".into(), 0);
            member.sources.insert("systemd".into());
            let base = serde_json::from_str(include_str!(
                "../../../../deploy/web/workspace/project.json"
            ))
            .unwrap();
            Fleet::open(&path, vec![member], base, seed).unwrap()
        };
        let mut fleet = open(true);
        let first = fleet.workspace.snapshot().unwrap();
        assert!(Rc::ptr_eq(&first, &fleet.workspace.snapshot().unwrap()));
        let grant = fleet
            .access(
                json!({"op":"grant","seconds":600,"device":31,"client":"Codex","services":false}),
            )
            .unwrap();
        let digest = sha(grant["token"].as_str().unwrap().as_bytes());
        let ping = json!({"jsonrpc":"2.0","id":1,"method":"ping"});
        assert!(fleet.mcp(&digest, &ping).is_ok());
        let shared = fleet
            .access(json!({"op":"grant","seconds":600,"device":31,
            "client":ADMIN,"services":true,"live":"assign_project"}))
            .unwrap();
        assert!(shared.get("token").is_none());
        let chat = fleet.chat().unwrap();
        let admin_digest = sha(chat["token"].as_str().unwrap().as_bytes());
        assert_ne!(digest, admin_digest);
        assert!(fleet.mcp(&admin_digest, &ping).is_ok());
        let id = shared["id"].as_str().unwrap();
        assert!(
            fleet
                .workspace
                .start_action(id, "inspect_device", 31)
                .is_err()
        );
        assert!(
            fleet
                .workspace
                .start_action(id, "assign_project", 32)
                .is_err()
        );
        fleet
            .workspace
            .checks
            .execute("UPDATE assistant_grant SET expires=?", [now()])
            .unwrap();
        assert!(matches!(fleet.mcp(&digest, &ping), Err(Fault::Denied)));
        assert!(fleet.chat().unwrap().is_null());
        assert!(
            fleet
                .workspace
                .start_action(id, "assign_project", 31)
                .is_err()
        );
        drop(fleet);
        let mut again = open(false);
        assert!(again.chat().unwrap().is_null());
        assert!(matches!(
            again.mcp(&admin_digest, &ping),
            Err(Fault::Denied)
        ));
        assert!(matches!(again.mcp(&digest, &ping), Err(Fault::Denied)));
        assert_eq!(
            again.access(json!({"op":"grants"})).unwrap()["grants"],
            json!([])
        );
    }
}
