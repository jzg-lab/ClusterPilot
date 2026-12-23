//! Project only a method, never a historical answer, user request or capability.
//! The registry and the live graph have to agree before any method can apply.
use super::*;
use clusterpilot_node::support::sha;
use rusqlite::Connection;

// The trace index is per workspace. A pinned copy is independent of the
// release role. Role-based reads also bind the particular assignment epoch.
pub(super) fn use_scope(
    r: &Registration,
    release_version: Option<i64>,
    exclude_release: bool,
) -> Outcome<String> {
    Ok(sha(&serde_json::to_vec(&(
        "git-head-v1",
        r,
        release_version,
        exclude_release,
    ))?))
}

fn method(
    db: &Connection,
    item: &ReviewedDispatch,
    slot: &Slot,
    current: &Catalog,
    revision: i64,
    release: Option<i64>,
) -> Outcome<Option<Value>> {
    let d = &item.dispatch;
    let v = &item.result;
    let r = &slot.registration;
    let role = if release.is_some() {
        "release"
    } else {
        "selected"
    };
    let tool = if release.is_some() {
        "read_release"
    } else {
        "read_copy"
    };
    let e = &item.receipt;
    let seen = &item.registry;
    if item.tool != tool
        || d["mode"] != role
        || d["copy"] != r.replica
        || seen["status"] != "matched"
        || seen["source"] != "target_registry"
        || seen["scope"] != role
        || seen["release_version"] != json!(release)
        || seen["graph_revision"] != item.revision
        || seen["target"]["name"] != slot.name
        || seen["target"]["host"] != current.host
        || seen["target"]["generation"] != r.generation
        || seen["target"]["version"] != r.version
        || d["policy"] != item.policy
        || d["generation"] != r.generation
        || d["release_version"] != json!(release)
        || e.initiator != ORIGIN
        || e.executor != r.host
        || e.relay.is_some()
        || e.inspected != slot.facts().map(|f| f.key())
        || v["request"] != e.request
        || v["sampled"] != e.observed
        || v["role"] != role
        || v["generation"] != r.generation
        || v["replica"] != slot.name
        || v["project"] != current.project
        || v["device"] != current.host
    {
        return Ok(None);
    }
    let owner = d["checked_owner"] == true;
    let builder = !d["builder_version"].is_null();
    if item.checks.len() != usize::from(owner) + usize::from(builder)
        || (owner
            && (item.revision != revision
                || !item.checks.iter().any(|(proof, f)| {
                    proof.inspected == [Key::Link(MAINTAINER)]
                        && f["source"] == "graph_owner"
                        && f["project"] == current.project
                        && f["subject"] == current.host
                        && f["version"] == revision
                })))
        || (builder
            && (d["builder_version"] != current.builder_version
                || !item.checks.iter().any(|(proof, f)| {
                    proof.inspected == [Key::Link(BUILDER)]
                        && f["source"] == "builder_registry"
                        && f["project"] == current.project
                        && f["subject"] == json!(current.relay)
                        && f["value"] == json!(current.relay_builds)
                        && f["version"] == current.builder_version
                })))
    {
        return Ok(None);
    }
    let proof = match target::recorded_in(db, &e.request) {
        Ok(value) => value,
        Err(Fault::Denied | Fault::Encoding(_)) => return Ok(None),
        Err(err) => return Err(err),
    };
    if proof.task != item.task
        || proof.actor != item.actor
        || proof.policy != item.policy
        || proof.registration != *r
        || proof.role != role
        || proof.request != e.request
        || proof.observed != e.observed
        || v["commit"] != proof.commit
        || v["branch"] != json!(proof.branch)
    {
        return Ok(None);
    }
    let mut steps = vec![];
    let mut topics = vec![];
    if owner {
        topics.push("owner");
        steps.push("有维护条件时，先用 verify_fact 查本次承载机的 owner");
    }
    if builder {
        topics.push("builder");
        steps.push("有构建条件时，先用 verify_fact 查本次项目的 builder");
    }
    if v.get("copy_dependency").is_some() {
        if v["copy_dependency"]["decision"]["connected"]["omitted"] != 0
            || v["copy_dependency"]["truncated"] != false
            || item.revision != revision
            || current.dependency.is_none()
        {
            return Ok(None);
        }
        topics.push("dependency");
        steps.push("要核对副本的依赖时，把数据库引用作为 dependency 一起传入");
    }
    if steps.is_empty() {
        steps.push(if release.is_some() {
            "按角色读时使用项目引用，按实际回执确认读到的副本"
        } else {
            "点名读取用已核对的副本引用，按实际回执确认分支和提交"
        });
    }
    Ok(Some(
        json!({"tool":tool,"topics":topics,"method":steps.join("。")}),
    ))
}

impl Session {
    pub(super) fn guidance(
        &self,
        k: &Kernel,
        db: &Connection,
        current: &Catalog,
        project: String,
        observed: i64,
    ) -> Outcome<Value> {
        let mut usage = json!({
            "source":"target_registry", "project":project, "graph_revision":self.stamp.revision,
            "scope":"registry", "examples":[],
            "note":"登记只说明副本归属和角色。项目依赖不代表每个副本都依赖，登记也不能证明线上运行版本。"
        });
        let fixed = match self.grant.scope.resource() {
            Scope::Release => None,
            Scope::Copy(id) => Some(id),
            _ => return Ok(usage),
        };
        let slot = current.target(fixed)?;
        let r = &slot.registration;
        let release = fixed.is_none().then_some(current.release_version);
        let bound =
            matches!(self.grant.scope, Scope::RecallRelease) || !self.fact_checks.is_empty();
        let note = match fixed {
            Some(_) if current.local() => {
                "只读本机工作树的 Git HEAD，不含未提交改动，不能证明线上运行版本。"
            }
            Some(_) => "只读点名的副本，发布角色变化也不换目标。项目依赖不能代替副本依赖。",
            None if bound => "按这次核实的发布角色读取。角色有变化即停止，缺少条件依据时不要读。",
            None => {
                "按执行时的发布角色读取，以回执确认实际副本。当前职责条件先查 verify_fact，未知时不要读。"
            }
        };
        usage["scope"] = json!(if fixed.is_some() {
            "selected"
        } else {
            "release"
        });
        usage["note"] = json!(note);
        if !self.grant.includes(r)
            || !self.grant.permits(fixed)
            || observed >= r.until
            || !self
                .seen
                .slot(r.replica)
                .is_ok_and(|s| s.registration == *r)
        {
            usage["status"] = json!("unavailable");
            return Ok(usage);
        }
        usage["release_version"] = json!(release);
        usage["target"] = json!({"name":slot.name,"host":current.host,
            "seen_ref":self.objects.get(&r.replica),"generation":r.generation,"version":r.version});
        let reference = Reference {
            at: self.stamp.clone(),
            id: r.replica,
        };
        match k.select(&self.context(), &reference, r) {
            Ok(_) => (),
            Err(Fault::Denied | Fault::Conflict) => {
                usage["status"] = json!("unresolved");
                usage["note"] = json!(
                    "登记与图中可见的项目、副本、承载机关联未能互证。保留未知，完成本次核对后由后台局部复查。"
                );
                return Ok(usage);
            }
            Err(err) => return Err(err),
        }
        usage["status"] = json!("matched");
        let scope = use_scope(r, release, false)?;
        let mut examples = vec![];
        for prior in k.reviewed_dispatches(&ctx("reviewer", "method", observed), &scope)? {
            if let Some(value) = method(db, &prior, slot, current, self.stamp.revision, release)?
                && !examples.contains(&value)
            {
                examples.push(value);
                if examples.len() == 3 {
                    break;
                }
            }
        }
        usage["examples"] = json!(examples);
        Ok(usage)
    }
}
