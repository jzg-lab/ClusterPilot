//! Standalone lab with synthetic projects. The owner web binary has its own entry point.
use std::{
    io::{self, BufRead, Write},
    path::Path,
};
include!("../src/bin/services/mod.rs");
const SAMPLE: Id = 32;
const LINUX: Id = 90;
fn seed(k: &mut Kernel, profile: &str) -> Outcome<()> {
    for grant in [
        policy("viewer", false, false),
        policy("registry", true, true),
        policy("owner", true, false),
        policy("review", false, true),
        policy("successor", false, false),
    ] {
        k.install(&grant)?;
    }
    let c = ctx("owner", "bootstrap");
    let mut base: Vec<Fact> =
        serde_json::from_str(include_str!("../../deploy/web/workspace/project.json"))?;
    for (id, name) in [(2, "客户相册"), (3, "工作室官网")] {
        base.push(Fact::object(id, Class::Entity("project".into()), name));
        base.push(Fact::Layer {
            object: id,
            layer: "projects".into(),
        });
    }
    if profile != "sample" {
        base.push(Fact::object(
            LINUX,
            Class::Entity("device".into()),
            "隔离 Linux",
        ));
        base.push(Fact::Layer {
            object: LINUX,
            layer: "hosts".into(),
        });
        base.push(attribute(LINUX, "设备编号", json!("Workspace")));
        base.push(attribute(LINUX, "设备职责", json!("隔离验证")));
    }
    base.push(attribute(1, "实验来源", json!(profile)));
    k.apply(
        &c,
        &Batch {
            at: k.stamp(&c)?,
            evidence: "隔离实验 · 项目快照副本与合成业务项目".into(),
            changes: base.into_iter().map(Edit::Put).collect(),
        },
    )?;
    Ok(())
}

impl Workspace {
    fn open(path: &Path, profile: String, until: i64) -> Outcome<Self> {
        if !valid_id(&profile) || until <= now() {
            return Err(Fault::Denied);
        }
        let device = if profile == "sample" { SAMPLE } else { LINUX };
        let new = !path.exists();
        let checks = clusterpilot_node::service_inventory::records::open(path, new)?;
        let mut kernel = Kernel::open(path)?;
        if new {
            seed(&mut kernel, &profile)?
        }
        if details(&mut kernel, 1)?.get("实验来源") != Some(&json!(profile)) {
            return Err(Fault::Denied);
        }
        Ok(Self {
            kernel,
            profile,
            device,
            until,
            cached: None,
            live_node: None,
            checks,
        })
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [dir, profile, until] = args.as_slice() else {
        return Err("use scripts/service_spaces.py".into());
    };
    let path = Path::new(dir).join("services.sqlite");
    let mut lab = Workspace::open(&path, profile.clone(), until.parse()?)?;
    let mut out = io::stdout().lock();
    // Only this private pipe accepts a collector report. The HTTP adapter
    // rejects reports, developer journal access and arbitrary graph writes.
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.len() > 524288 {
            return Err("input too large".into());
        }
        let result = serde_json::from_str::<Value>(&line)
            .map_err(Fault::from)
            .and_then(|v| {
                // A separately launched reader may have been granted one
                // inspection. Reopen on an explicit refresh, never replay
                // an old user choice against a different revision.
                if v == "workspace" && matches!(lab.live(), Err(Fault::Stale)) {
                    lab = Workspace::open(&path, profile.clone(), lab.until)?;
                }
                if let Some(id) = v.get("audit").and_then(Value::as_str) {
                    let r = ctx("review", id);
                    let task = lab.kernel.task_entry(&r)?;
                    let journal = lab.kernel.journal(&r)?;
                    return Ok(json!({"entry":task,"journal":journal}));
                }
                if let Some(input) = v.get("successor") {
                    lab.live()?;
                    if input == "workspace" {
                        let at = lab.kernel.stamp(&ctx("successor", "view"))?;
                        return Ok(json!({"at":at,"device":lab.device}));
                    }
                    return lab.read(input.clone(), "successor");
                }
                lab.call(v)
            });
        writeln!(out, "{}", response(result))?;
        out.flush()?;
    }
    Ok(())
}
