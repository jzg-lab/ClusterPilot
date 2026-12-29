//! Owner-only service inventory. Live observations have their own trusted
//! transport. Only an offline, create-once import may provide older readings.
use std::{
    io::{self, BufRead, Write},
    path::Path,
};
include!("services/mod.rs");
#[path = "services/fleet.rs"]
mod fleet;
use fleet::Member;

impl Workspace {
    fn open_live(
        path: &Path,
        node: String,
        profile: String,
        until: i64,
        base: Vec<Fact>,
    ) -> Outcome<Self> {
        if until <= now() || until > now() + 7 * 86400 {
            return Err(Fault::Denied);
        }
        let single = Member::single(node, profile, until);
        Self::open_members(path, &[single], base, false)
    }

    fn open_members(
        path: &Path,
        members: &[Member],
        mut base: Vec<Fact>,
        shared: bool,
    ) -> Outcome<Self> {
        let new = !path.exists();
        let checks = clusterpilot_node::service_inventory::records::open(path, new)?;
        let mut kernel = Kernel::open(path)?;
        let first = members.first().ok_or(Fault::Denied)?;
        let mut bindings = Vec::new();
        for (i, member) in members.iter().enumerate() {
            let (device, label) = member.lookup(&base)?;
            let slot = if shared {
                Some(10_000 + i as Id * 30_000)
            } else {
                None
            };
            let binding = if shared {
                json!([
                    member.profile,
                    member.node,
                    device,
                    slot,
                    member.units,
                    member.sources
                ])
            } else {
                json!([member.profile, member.node, device])
            };
            if new {
                let known = member.known(&base, device)?;
                base.push(attribute(device, "自检映射", json!(known)));
                base.push(attribute(device, "自检设备", json!(label)));
                base.push(attribute(device, "绑定来源", binding.clone()));
                if let Some(start) = slot {
                    base.push(attribute(device, "服务起点", json!(start)));
                }
            }
            bindings.push((device, binding));
        }
        if new {
            for grant in [
                policy("viewer", false, false),
                policy("registry", true, true),
                policy("owner", true, false),
                policy("review", false, true),
            ] {
                kernel.install(&grant)?;
            }
            let c = ctx("owner", "bootstrap");
            kernel.apply(
                &c,
                &Batch {
                    at: kernel.stamp(&c)?,
                    evidence: "所有者指定的设备与项目快照".into(),
                    changes: base.into_iter().map(Edit::Put).collect(),
                },
            )?;
        }
        for (id, binding) in &bindings {
            if details(&mut kernel, *id)?.get("绑定来源") != Some(binding) {
                return Err(Fault::Denied);
            }
        }
        let device = bindings[0].0;
        let node = first.node.clone();
        let profile = first.profile.clone();
        // The dated owner catalog remains readable after collection expires.
        // All new reads are independently gated by each member's deadline.
        let until = if shared { i64::MAX } else { first.until };
        Ok(Self {
            checks,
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
        self.accept(&input["receipt"], false)
    }
    fn accept(&mut self, receipt: &Value, initial_archive: bool) -> Outcome<Value> {
        let id = receipt["request_id"].as_str().ok_or(Fault::Denied)?;
        if id.len() != 32
            || !id.bytes().all(|c| c.is_ascii_hexdigit())
            || receipt["node"].as_str() != self.live_node.as_deref()
        {
            return Err(Fault::Denied);
        }
        let report: clusterpilot_node::service_inventory::Report =
            serde_json::from_value(receipt["services"].clone())?;
        if !report.valid(if initial_archive {
            report.observed
        } else {
            now()
        }) || report.profile != self.profile
        {
            return Err(Fault::Denied);
        }
        let current = self.snapshot()?;
        self.run(
            json!({"service":{"op":"inspect","at":self.live()?,"device":self.device,
        "request":current.request,"services":[],"projects":[]},"report":report}),
            Some(id.into()),
            initial_archive,
            None,
        )
    }
}
#[path = "services/snapshot.rs"]
mod snapshot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [mode, from, to] = args.as_slice() {
        match mode.as_str() {
            "--snapshot" => return snapshot::inventory(Path::new(from), Path::new(to)),
            "--snapshot-project" => return snapshot::project(Path::new(from), Path::new(to)),
            _ => (),
        }
    }
    if let [mode, enrollment, dir] = args.as_slice()
        && matches!(mode.as_str(), "--fleet" | "--seed")
    {
        return fleet::serve(mode == "--seed", enrollment, dir);
    }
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
        stored["observed"] = json!(yesterday);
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
        // Fail the host write after graph staging. The same owner decision
        // must remain valid after reopening the unchanged workspace.
        w.checks
            .execute_batch(
                "CREATE TRIGGER reject_delta BEFORE INSERT ON service_delta
            BEGIN SELECT RAISE(ABORT, 'simulated inventory failure'); END;",
            )
            .unwrap();
        assert!(matches!(
            w.dispatch_live(choice.clone()),
            Err(Fault::Storage(_))
        ));
        assert_eq!(w.dispatch_live(view.clone()).unwrap()["at"], v["at"]);
        w.checks.execute_batch("DROP TRIGGER reject_delta").unwrap();
        drop(w);
        let mut w = open("testC").unwrap();
        let unchanged = w.dispatch_live(view.clone()).unwrap();
        assert_eq!(unchanged["at"], v["at"]);
        assert_eq!(unchanged["discovery"]["asking"], json!([10000]));
        assert_eq!(w.dispatch_live(choice.clone()).unwrap()["verified"], 8);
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
