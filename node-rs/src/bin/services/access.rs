//! Existing grants are catalog-only. A separately requested live action is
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

fn ensure_grants(db: &rusqlite::Connection) -> Outcome<()> {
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

impl Fleet {
    pub(super) fn access(&self, input: Value) -> Outcome<Value> {
        let action: Action = serde_json::from_value(input)?;
        let db = &self.workspace.checks;
        ensure_grants(db)?;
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
                if !matches!(client.as_str(), "Codex" | "Claude Code" | "Orca" | "MCP")
                    || !matches!(seconds, 600 | 3600 | 86400)
                    || match live.as_deref() {
                        None => false,
                        Some("inspect_device") => !services || !member.active(),
                        Some("read_capacity") => member.node == "A",
                        _ => true,
                    }
                {
                    return Err(Fault::Denied);
                }
                let db = db.unchecked_transaction()?;
                db.execute("DELETE FROM assistant_grant WHERE expires<=?", [time])?;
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
                Ok(json!({"id":id,"token":secret,"expires":expires}))
            }
            Action::Revoke { id } => {
                db.execute("DELETE FROM assistant_grant WHERE id=?", [id])?;
                Ok(json!({"revoked":true}))
            }
        }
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
        ensure_grants(&self.workspace.checks)?;
        let grant = self.workspace.checks.query_row(
            "SELECT id,device,node,services,expires FROM assistant_grant WHERE digest=? AND expires>?",
            params![digest,now()], |r| Ok((r.get::<_,String>(0)?,r.get::<_,Id>(1)?,
            r.get::<_,String>(2)?,r.get::<_,bool>(3)?,r.get::<_,i64>(4)?))).optional()?;
        let Some((grant, device, node, services, expires)) = grant else {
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
                    tools.push(json!({"name":"list_services",
                        "description":"Read up to 12 services and confirmed project names on this device. Continue with next. Missing data is unknown.",
                        "inputSchema":{"type":"object","properties":{"start":{"type":"integer","minimum":0,"maximum":2048},
                        "source":{"type":"string","enum":["systemd","compose","docker"]},"scope":{"type":"string","minLength":1,"maxLength":96},
                        "role":{"type":"string","minLength":1,"maxLength":96}},"additionalProperties":false},
                        "annotations":{"readOnlyHint":true}}));
                }
                if let Some((op, started, _, _)) = &action {
                    let empty =
                        json!({"type":"object","properties":{},"additionalProperties":false});
                    if started.is_none()
                        && (op != "inspect_device" || self.devices[&device].active())
                    {
                        let inspect = op == "inspect_device";
                        tools.push(json!({"name":op,"inputSchema":empty,"description":if inspect{
                            "仅一次。请求获准设备立即自检，更新清单。检查 complete 和回执，未确认时不要重试。"
                        }else{"仅一次。读取获准设备当前内存、磁盘和线程数。保留采样时间和回执。"},
                        "annotations":{"readOnlyHint":!inspect,"destructiveHint":false,"idempotentHint":false}}));
                    }
                    tools.push(json!({"name":"action_status","description":"查看本次授权的现场操作状态和回执，无副作用。没有回执不代表成功。",
                    "inputSchema":empty,"annotations":{"readOnlyHint":true}}));
                }
                json!({"tools":tools})
            }
            "tools/call" => {
                let mut query = json!({"op":"summary","device":device,"at":self.workspace.live()?});
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match params["name"].as_str() {
                    Some("device_overview") if args == json!({}) => {}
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
                        let time = now();
                        if time >= expires || self.workspace.checks.execute(
                            "UPDATE assistant_action SET started=? WHERE grant_id=? AND started IS NULL",
                            params![time, grant],
                        )? != 1 {
                            return Err(Fault::Denied);
                        }
                        return Ok(json!({"action":name,"node":node,"id":id,"expires":expires}));
                    }
                    Some("list_services")
                        if services
                            && args.as_object().is_some_and(|a| {
                                a.iter().all(|(k, v)| match k.as_str() {
                                    "start" => v.as_u64().is_some_and(|i| i <= 2048),
                                    "source" => {
                                        matches!(v.as_str(), Some("compose" | "docker" | "systemd"))
                                    }
                                    "scope" | "role" => v.as_str().is_some_and(|s| {
                                        (1..=96).contains(&s.len())
                                            && !s.chars().any(char::is_control)
                                    }),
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
                let mut page = self
                    .workspace
                    .lookup(catalog::Lookup::parse(&query)?, "viewer")?;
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
                if let Some(items) = page.get_mut("services").and_then(Value::as_array_mut) {
                    for item in items {
                        item.as_object_mut().unwrap().retain(|k, _| {
                            matches!(
                                k.as_str(),
                                "source"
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
        let grant = fleet
            .access(
                json!({"op":"grant","seconds":600,"device":31,"client":"Codex","services":false}),
            )
            .unwrap();
        let digest = sha(grant["token"].as_str().unwrap().as_bytes());
        let ping = json!({"jsonrpc":"2.0","id":1,"method":"ping"});
        assert!(fleet.mcp(&digest, &ping).is_ok());
        fleet
            .workspace
            .checks
            .execute("UPDATE assistant_grant SET expires=?", [now()])
            .unwrap();
        assert!(matches!(fleet.mcp(&digest, &ping), Err(Fault::Denied)));
        drop(fleet);
        let mut again = open(false);
        assert!(matches!(again.mcp(&digest, &ping), Err(Fault::Denied)));
        assert_eq!(
            again.access(json!({"op":"grants"})).unwrap()["grants"],
            json!([])
        );
    }
}
