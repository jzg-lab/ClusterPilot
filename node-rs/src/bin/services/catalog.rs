//! Scoped, read-only service lookups. Never deliver instance identifiers,
//! the owner's form, or unrelated rows to an assistant.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Lookup {
    pub device: Id,
    pub at: Stamp,
    op: String,
    source: Option<String>,
    scope: Option<String>,
    role: Option<String>,
    id: Option<Id>,
    #[serde(default)]
    start: usize,
    #[serde(default)]
    history: bool,
}

impl Lookup {
    pub(super) fn parse(body: &Value) -> Outcome<Self> {
        if body
            .as_object()
            .is_none_or(|v| v.values().any(Value::is_null))
        {
            return Err(Fault::Invalid("catalog"));
        }
        Ok(serde_json::from_value(body.clone())?)
    }
}

impl Workspace {
    pub(super) fn lookup(&mut self, q: Lookup, actor: &str) -> Outcome<Value> {
        self.live()?;
        if q.device != self.device
            || !matches!(actor, "viewer" | "successor")
            || actor == "successor" && self.live_node.is_some()
        {
            return Err(Fault::Denied);
        }
        let c = ctx(actor, "view");
        let at = self.kernel.stamp(&c)?;
        if at != q.at {
            return Err(Fault::Stale);
        }
        let device = self.kernel.query(
            &c,
            Query::Details {
                object: Reference {
                    id: q.device,
                    at: at.clone(),
                },
                wiki: false,
            },
        )?;
        let scan = self.snapshot()?.at_time(c.now);
        if scan.request.is_some()
            && !device
                .fields
                .get("自检清单")
                .is_some_and(|s| !s.conflict && s.value.is_some())
        {
            return Err(Fault::Denied);
        }
        let mut out = scan.summary();
        out["at"] = json!(at);
        out["expired"] = json!(scan.expired(c.now));
        out["scope_note"] = json!(
            "仅为上次获准清单。未找到不能排除部署，程序状态不能证明业务可用。项目以登记关系为准。"
        );
        if q.op == "summary" {
            if q.source.is_some()
                || q.scope.is_some()
                || q.role.is_some()
                || q.id.is_some()
                || q.history
                || q.start != 0
            {
                return Err(Fault::Invalid("summary"));
            }
            return Ok(out);
        }
        if q.op != "list"
            || q.start > 2048
            || q.source
                .as_deref()
                .is_some_and(|s| !matches!(s, "compose" | "docker" | "systemd"))
            || [&q.role, &q.scope]
                .into_iter()
                .flatten()
                .any(|s| s.is_empty() || s.len() > 96)
        {
            return Err(Fault::Invalid("filter"));
        }
        let rows: Vec<_> = scan
            .items
            .iter()
            .filter(|r| {
                let m = &r.reading;
                r.current != q.history
                    && q.id.is_none_or(|id| id == r.id)
                    && q.source.as_ref().is_none_or(|v| v == &m.source)
                    && q.scope.as_ref().is_none_or(|v| v == &m.scope)
                    && q.role.as_ref().is_none_or(|v| v == &m.role)
            })
            .collect();
        let covered = scan.covers(q.source.as_deref()) && !scan.expired(c.now);
        let mut services = vec![];
        for r in rows.iter().skip(q.start).take(12) {
            let m = &r.reading;
            let mut projects = vec![];
            let mut truncated = false;
            if let Some(id) = r.object
                && !r.projects.is_empty()
            {
                let page = self.kernel.query(
                    &c,
                    Query::Explore {
                        walk: Walk {
                            root: Reference { id, at: at.clone() },
                            steps: vec![Hop {
                                direction: Direction::Incoming,
                                kind: None,
                            }],
                            repeat: false,
                        },
                        budget: Budget {
                            scans: 1024,
                            output: 128,
                        },
                    },
                )?;
                truncated = page.truncated;
                for doc in page.facts {
                    if let Fact::Link {
                        source,
                        target,
                        kind: Kind::Related(label),
                        until: None,
                        ..
                    } = doc.fact
                        && target == id
                        && (!r.editable || label == "使用")
                        && r.projects.contains(&source)
                        && !projects.iter().any(|p: &Value| p["id"] == source)
                        && let Some(n) = page.nodes.iter().find(|n| {
                            n.id == source && matches!(&n.class,Class::Entity(t) if t=="project")
                        })
                    {
                        projects.push(json!({"id":source,"name":n.name,"evidence":doc.evidence}));
                    }
                }
            }
            services.push(
                json!({"id":r.id,"object":r.object,"source":m.source,"scope":m.scope,"role":m.role,"pending":scan.pending(r),
                "instances":m.instances,"running":m.running,"state":m.state,"current":r.current,
                "projects":projects,"project_confirmed":!projects.is_empty(),
                "links_truncated":truncated || projects.len()!=r.projects.len()}),
            );
        }
        if at != self.kernel.stamp(&c)? {
            return Err(Fault::Stale);
        }
        out["found_in_sample"] = json!(!rows.is_empty());
        out["source_covered"] = json!(covered);
        out["match"] = json!(match rows.len() {
            0 if !covered && !q.history => "unknown",
            0 => "not_in_sample",
            1 => "one",
            _ => "multiple",
        });
        out["services"] = json!(services);
        out["total"] = json!(rows.len());
        out["next"] = json!((q.start + 12 < rows.len()).then_some(q.start + 12));
        Ok(out)
    }
}
