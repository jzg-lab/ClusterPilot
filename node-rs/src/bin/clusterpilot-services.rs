//! Owner-only durable workspace for one explicitly enrolled inventory source.
//! The gateway wraps ALL browser input as "owner". Only its own read from the
//! local controller can arrive as "receipt". No general graph mutation API.
use std::{
    io::{self, BufRead, Write},
    path::Path,
};
include!("services/mod.rs");

impl Workspace {
    fn open_live(
        path: &Path,
        node: String,
        profile: String,
        until: i64,
        base: Vec<Fact>,
    ) -> Outcome<Self> {
        if !valid_id(&node)
            || !valid_id(&profile)
            || profile == "sample"
            || until <= now()
            || until > now() + 7 * 86400
        {
            return Err(Fault::Denied);
        }
        let ids = base
            .iter()
            .filter_map(|f| match f {
                Fact::Attribute {
                    object,
                    field,
                    value,
                    ..
                } if field == "设备编号" && value == &node => Some(*object),
                _ => None,
            })
            .collect::<Vec<_>>();
        let [device] = ids.as_slice() else {
            return Err(Fault::Denied);
        };
        let device = *device;
        let label = base
            .iter()
            .find_map(|f| match f {
                Fact::Object {
                    id,
                    class: Class::Entity(kind),
                    name,
                    ..
                } if *id == device && kind == "device" => Some(name.clone()),
                _ => None,
            })
            .ok_or(Fault::Denied)?;
        let new = !path.exists();
        let mut kernel = Kernel::open(path)?;
        let binding = json!([profile, node, device]);
        if new {
            for grant in [
                policy("viewer", false, false),
                policy("registry", true, true),
                policy("owner", true, false),
                policy("review", false, true),
            ] {
                kernel.install(&grant)?;
            }
            // A device cannot choose a graph ID. Only an independent
            // registration in the owner's release can match an existing unit.
            let mut known = BTreeMap::new();
            for f in &base {
                if let Fact::Attribute{object,field,value,..}=f && field=="自检登记" && *object<1000 && base.iter().any(|e|matches!(e,Fact::Link{source,target,kind:Kind::HostedOn,until:None,..} if source==object&&*target==device)){
                    let key:(String,String)=serde_json::from_value(value.clone())?;
                    let name=base.iter().find_map(|row|match row {
                        Fact::Object{id,class:Class::Entity(kind),name,..} if id==object&&kind=="service"=>Some(name.clone()),
                        _=>None
                    }).ok_or(Fault::Denied)?;
                    if known.insert(key,(*object,name)).is_some(){return Err(Fault::Conflict)}
                }
            }
            let mut facts = base;
            facts.push(attribute(
                device,
                "自检映射",
                json!(known.into_iter().collect::<Vec<_>>()),
            ));
            facts.push(attribute(device, "自检设备", json!(label)));
            facts.push(attribute(device, "绑定来源", binding.clone()));
            let c = ctx("owner", "bootstrap");
            kernel.apply(
                &c,
                &Batch {
                    at: kernel.stamp(&c)?,
                    evidence: "所有者指定的设备与项目快照".into(),
                    changes: facts.into_iter().map(Edit::Put).collect(),
                },
            )?;
        }
        if details(&mut kernel, device)?.get("绑定来源") != Some(&binding) {
            return Err(Fault::Denied);
        }
        let checks = rusqlite::Connection::open(path)?;
        checks.execute_batch(
            "CREATE TABLE IF NOT EXISTS service_check(
            slot INTEGER PRIMARY KEY CHECK(slot=1), anchor TEXT NOT NULL,
            observed INTEGER NOT NULL, request TEXT NOT NULL)",
        )?;
        Ok(Self {
            checks: Some(checks),
            kernel,
            profile,
            device,
            until,
            cached: None,
            live_node: Some(node),
        })
    }
    fn dispatch_live(&mut self, input: Value) -> Outcome<Value> {
        self.live()?;
        if let Some(owner) = input.get("owner") {
            if owner.get("report").is_some() {
                return Err(Fault::Denied);
            }
            return self.call(owner.clone());
        }
        let receipt = &input["receipt"];
        let id = receipt["request_id"].as_str().ok_or(Fault::Denied)?;
        if id.len() != 32
            || !id.bytes().all(|c| c.is_ascii_hexdigit())
            || receipt["node"].as_str() != self.live_node.as_deref()
        {
            return Err(Fault::Denied);
        }
        let report: clusterpilot_node::service_inventory::Report =
            serde_json::from_value(receipt["services"].clone())?;
        if !report.valid(now()) || report.profile != self.profile {
            return Err(Fault::Denied);
        }
        let current = self.snapshot()?;
        self.run(
            json!({"service":{"op":"inspect","at":self.live()?,"device":self.device,
        "request":current.request,"services":[],"projects":[]},"report":report}),
            Some(id.into()),
        )
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [node, profile, until, dir] = args.as_slice() else {
        return Err("expected enrolled inventory".into());
    };
    let base = serde_json::from_slice(&std::fs::read("project.json")?)?;
    let mut workspace = Workspace::open_live(
        &Path::new(dir).join("services.sqlite"),
        node.clone(),
        profile.clone(),
        until.parse()?,
        base,
    )?;
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.len() > 524288 {
            return Err("input too large".into());
        }
        let result = serde_json::from_str(&line)
            .map_err(Fault::from)
            .and_then(|v| workspace.dispatch_live(v));
        writeln!(out, "{}", response(result))?;
        out.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_owner_registered_units_match_preexisting_services() {
        let dir = tempfile::tempdir().unwrap();
        let mut base: Vec<Fact> =
            serde_json::from_str(include_str!("../../../deploy/web/workspace/project.json"))
                .unwrap();
        base.push(attribute(
            42,
            "自检登记",
            json!(["example.service", "approved-unit"]),
        ));
        let mut w = Workspace::open_live(
            &dir.path().join("db"),
            "C".into(),
            "unit".into(),
            now() + 900,
            base,
        )
        .unwrap();
        w.dispatch_live(json!({"receipt":{"request_id":"f".repeat(32),"node":"C","services":{
          "observed":now()-1,"profile":"unit","coverage":[{"source":"systemd","count":1,"ok":true}],
          "items":[{"source":"systemd","role":"example.service","scope":"system","identity":"approved-unit","instances":1,"running":1,"state":"running"}]}}})).unwrap();
        let v = w.dispatch_live(json!({"owner":"workspace"})).unwrap();
        assert_eq!(v["discovery"]["items"][0]["id"], 42);
        assert_eq!(v["discovery"]["added"], json!([]));
    }
    #[test]
    fn day_old_inventory_is_dated_and_remains_usable() {
        let dir = tempfile::tempdir().unwrap();
        let yesterday = now() - 86400;
        let until = now() + 86400;
        let open = || {
            Workspace::open_live(
                &dir.path().join("db"),
                "C".into(),
                "daily".into(),
                until,
                serde_json::from_str(include_str!("../../../deploy/web/workspace/project.json"))
                    .unwrap(),
            )
            .unwrap()
        };
        let mut w = open();
        let report = |id: &str, at: i64| {
            json!({"receipt":{"node":"C","request_id":id.repeat(32),"services":{
            "profile":"daily","observed":at,"coverage":[{"source":"docker","count":1,"ok":true}],
            "items":[{"source":"docker","scope":"docker","role":"photos","identity":"batch-instance","instances":1,"running":1,"state":"running"}]}}})
        };
        // Never accept a day-old packet. Age the stored timestamp instead.
        assert!(w.dispatch_live(report("a", yesterday)).is_err());
        w.dispatch_live(report("b", now() - 5)).unwrap();
        let v = w.dispatch_live(json!({"owner":"workspace"})).unwrap();
        let action = json!({"owner":{"service":{"op":"assign","at":v["at"],"request":v["discovery"]["request"],
            "device":32,"services":[10000],"projects":[1]}}});
        w.dispatch_live(action).unwrap();
        let mut stored = details(&mut w.kernel, 32).unwrap()["自检清单"].clone();
        stored[1] = json!(yesterday);
        let c = ctx("owner", "age-test");
        w.kernel
            .apply(
                &c,
                &Batch {
                    at: w.kernel.stamp(&c).unwrap(),
                    evidence: "模拟次日读回".into(),
                    changes: vec![Edit::Put(attribute(32, "自检清单", stored))],
                },
            )
            .unwrap();
        drop(w);
        let mut w = open();
        let v = w.dispatch_live(json!({"owner":"workspace"})).unwrap();
        assert_eq!(v["until"], until);
        assert_eq!(v["discovery"]["status_at"], yesterday);
        assert_eq!(v["discovery"]["items"][0]["current"], true);
        assert_eq!(v["discovery"]["items"][0]["projects"], json!([1]));
        let result = w.dispatch_live(report("c", now())).unwrap();
        assert_eq!(result["changed"], false);
        let refreshed = w.dispatch_live(json!({"owner":"workspace"})).unwrap();
        assert_eq!(refreshed["at"], v["at"]);
        assert_eq!(refreshed["discovery"]["status_at"], result["observed"]);
        assert_eq!(refreshed["discovery"]["last_request"], "c".repeat(32));
    }

    #[test]
    fn owner_choice_survives_reopen_not_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let open = |profile: &str| {
            Workspace::open_live(
                &dir.path().join("db"),
                "C".into(),
                profile.into(),
                now() + 900,
                serde_json::from_str(include_str!("../../../deploy/web/workspace/project.json"))
                    .unwrap(),
            )
        };
        let mut w = open("testC").unwrap();
        let report = |id: &str, instance: &str, t: i64| {
            json!({"receipt":{"request_id":id.repeat(32),"node":"C","services":{
         "observed":t,"profile":"testC","coverage":[{"source":"compose","count":1,"ok":true}],
         "items":[{"source":"compose","role":"web","scope":"gallery","identity":instance,"instances":1,"running":1,"state":"running"}]}}})
        };
        let first = report("a", "instance1", now() - 4);
        let view = json!({"owner":"workspace"});
        assert!(w.dispatch_live(json!({"owner":first})).is_err());
        assert!(
            w.dispatch_live(json!({"owner":{"report":first["receipt"]["services"]}}))
                .is_err()
        );
        let mut wrong = first.clone();
        wrong["receipt"]["node"] = json!("B");
        assert!(w.dispatch_live(wrong).is_err());
        w.dispatch_live(first.clone()).unwrap();
        assert!(
            w.dispatch_live(first.clone()).unwrap()["message"]
                .as_str()
                .unwrap()
                .contains("最新摘要")
        );
        let mut collision = first.clone();
        collision["receipt"]["services"]["items"][0]["identity"] = json!("replaced");
        assert!(w.dispatch_live(collision).is_err());
        let v = w.dispatch_live(view.clone()).unwrap();
        assert_eq!(v["discovery"]["asking"], json!([10000]));
        let choice = json!({"owner":{"service":{"op":"assign","at":v["at"],"request":v["discovery"]["request"],"device":32,
          "services":[10000],"projects":[],"new_project":"客户相册"}}});
        assert_eq!(w.dispatch_live(choice.clone()).unwrap()["verified"], 5);
        assert!(w.dispatch_live(choice).is_err());
        drop(w);
        assert!(open("other").is_err());
        let mut w = open("testC").unwrap();
        let before = w.live().unwrap();
        let unchanged = w
            .dispatch_live(report("b", "instance1", now() - 3))
            .unwrap();
        assert_eq!(unchanged["changed"], false);
        assert_eq!(unchanged["checked"], 0);
        assert_eq!(w.live().unwrap(), before);
        drop(w);
        let mut w = open("testC").unwrap();
        let v = w.dispatch_live(view.clone()).unwrap();
        assert_eq!(v["discovery"]["items"][0]["projects"], json!([1001]));
        assert_eq!(v["discovery"]["last_request"], "b".repeat(32));
        assert_eq!(v["discovery"]["added"], json!([]));
        assert_eq!(v["until"], w.until);
        assert_eq!(v["discovery"]["observed"], unchanged["observed"]);
        assert!(w.dispatch_live(first.clone()).is_err());
        assert_eq!(v["discovery"]["asking"], json!([]));
        w.dispatch_live(report("c", "instance2", now() - 2))
            .unwrap();
        let v = w.dispatch_live(view.clone()).unwrap();
        assert_eq!(v["discovery"]["asking"], json!([10010]));
        assert_eq!(v["discovery"]["items"][0]["projects"], json!([]));
        assert_eq!(v["discovery"]["items"][1]["current"], false);
        assert!(w.dispatch_live(first).is_err());
        w.until = now();
        assert!(w.dispatch_live(view).is_err());
    }
}
