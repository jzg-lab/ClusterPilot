use super::*;
use process::command;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use std::{
    os::unix::process::CommandExt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Health {
    state: String,
    release_id: String,
    version: u64,
    checked_unix: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    reason: String,
}
impl Health {
    fn record(&mut self, a: &App, state: &str, version: u64, reason: &str) -> Result<()> {
        let t = now();
        if self.state == state
            && self.version == version
            && self.reason == reason
            && (0..3).contains(&(t - self.checked_unix))
        {
            return Ok(());
        }
        let next = Self {
            state: state.into(),
            release_id: a.id().into(),
            version,
            checked_unix: t,
            reason: reason.into(),
        };
        save(&a.root.join("service.json"), &next)?;
        *self = next;
        Ok(())
    }
}
impl App {
    fn health(&self) -> Health {
        load(&self.root.join("service.json")).unwrap_or_else(|_| Health {
            state: "unknown".into(),
            ..Default::default()
        })
    }
    pub fn wait_healthy(&self, id: &str, secs: u64) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            let h = self.health();
            if self.running()?
                && h.release_id == id
                && (0..8).contains(&now().saturating_sub(h.checked_unix))
            {
                if h.state == "ready" {
                    return Ok(());
                }
                if h.state == "failed" {
                    return Err(bad(&format!("node failed to start: {}", h.reason)));
                }
            }
            if Instant::now() >= end {
                return Err(bad("no fresh health report, inspect status"));
            }
            sleep(Duration::from_millis(150))
        }
    }
    pub fn start(&self) -> Result<()> {
        let c = self.config()?;
        self.snapshot(&c)?;
        let active = self.running()?;
        if !active {
            remove(&self.root.join("stop"))?;
            remove(&self.root.join("service.json"))?;
            let mut child = command(self.bin.join("cpilot"));
            child
                .arg("run")
                .env("CPILOT_DETACH", "1")
                .current_dir(&self.root);
            let mut p = child.spawn()?;
            std::thread::spawn(move || {
                let _ = p.wait();
            });
        }
        let result = self
            .wait_healthy(self.id(), 25)
            .and_then(|_| self.snapshot(&c).map(drop));
        if !active && result.is_err() {
            self.stop()?;
        }
        result
    }
    pub fn stop(&self) -> Result<()> {
        if self.running()? {
            save(&self.root.join("stop"), &true)?;
            let end = Instant::now() + Duration::from_secs(22);
            while self.running()? {
                if Instant::now() > end {
                    return Err(bad("service has not stopped"));
                }
                sleep(Duration::from_millis(100))
            }
        }
        let _service = lock(&self.root.join("service.lock"))?;
        self.confirm_filter()?;
        match load::<Health>(&self.root.join("service.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Ok(h) if h.state == "stopped" => Ok(()),
            _ => Err(bad(
                "node service exited without confirming shutdown, inspect status",
            )),
        }
    }
    pub fn confirm_filter(&self) -> Result<()> {
        if !exists(&self.root.join("device/config.json")) {
            return Ok(());
        }
        filter::Guard::default()
            .stop(&self.config()?)
            .map_err(|_| bad("native overlay filter cleanup is unconfirmed"))
    }
    fn reconcile(&self, i: &mut Installation) -> Result<PathBuf> {
        let selected = fs::read_link(self.root.join("current"))?;
        if selected == Path::new("releases").join(&i.active) {
            return Ok(selected);
        }
        let _admin = match lock(&self.root.join("admin.lock")) {
            Ok(f) => f,
            Err(e) if busy(&e) => return Ok(selected),
            Err(e) => return Err(e),
        };
        let current = self.metadata()?;
        if current.removed || current.pin != i.pin {
            return Err(bad("installation changed, cannot resume service"));
        }
        self.recover(&current)?;
        *i = current;
        Ok(Path::new("releases").join(&i.active))
    }
    pub fn supervise(&self, mut i: Installation) -> Result<Value> {
        if std::env::var_os("CPILOT_DETACH").is_some() {
            rustix::process::setsid()?;
        }
        let _service = lock(&self.root.join("service.lock"))?;
        let end = Arc::new(AtomicBool::new(false));
        for sig in [SIGTERM, SIGINT, SIGHUP] {
            signal_hook::flag::register(sig, end.clone())?;
        }
        let c = self.config()?;
        let mut s = mesh::Session::default();
        let mut h = Health::default();
        let mut timer = renewal::Timer::default();
        let op = (|| -> Result<Option<PathBuf>> {
            loop {
                if end.load(Ordering::Acquire) || exists(&self.root.join("stop")) {
                    remove(&self.root.join("stop"))?;
                    return Ok(None);
                }
                let dest = self.reconcile(&mut i)?;
                if dest != Path::new("releases").join(self.id()) {
                    let id = dest
                        .file_name()
                        .and_then(|v| v.to_str())
                        .ok_or_else(|| bad("invalid release"))?;
                    if unhex::<32>(id).is_err() || dest != Path::new("releases").join(id) {
                        return Err(bad("unexpected release link"));
                    }
                    let next = self.at(id);
                    next.check(&i.pin)?;
                    return Ok(Some(next.bin.join("cpilot")));
                }
                let mut v = 0;
                let outcome = self.snapshot(&c).and_then(|view| {
                    v = view.status.head.version;
                    s.apply(self, &c, &view, || h.record(self, "starting", v, ""))?;
                    timer.tick(self, &view);
                    Ok(())
                });
                if let Err(e) = outcome {
                    if !c.native && h.state == "ready" {
                        crate::network::retirement::finish_forward(&self.net());
                    }
                    s.stop();
                    let reason = if s.filter.stop(&c).is_err() {
                        "filter_cleanup_unconfirmed".into()
                    } else {
                        e.to_string()
                    };
                    h.record(self, "failed", v, &reason)?;
                } else {
                    h.record(self, "ready", v, "")?
                }
                sleep(Duration::from_millis(500))
            }
        })();
        timer.finish();
        s.stop();
        if let Err(e) = s.filter.stop(&c) {
            let _ = self.audit("filter_cleanup", &json!({"confirmed":false}));
            h.record(self, "failed", h.version, "filter_cleanup_unconfirmed")?;
            return Err(e);
        }
        if let Some(next) = op? {
            h.record(self, "switching", 0, "")?;
            return Err(command(next).arg("run").exec());
        }
        h.record(self, "stopped", 0, "")?;
        Ok(Value::Null)
    }
    pub fn status(&self, m: &Manifest) -> Result<Value> {
        let mut r = json!({"state":"installed","release":m.serial,"platform":m.platform});
        if !exists(&self.root.join("device")) {
            return Ok(r);
        }
        let c = self.config()?;
        r["device"] = json!(c.name);
        r["generation"] = json!(c.generation);
        r["address"] = json!(c.ip);
        r["native"] = json!(c.native);
        r["network_pin"] = json!(format!("{}@{}", c.network, c.root));
        if !exists(&self.net().join("00000000000000000001.decision")) {
            r["state"] = json!("pending_approval");
            return Ok(r);
        }
        let v = self.call("status", &[])?;
        let t = now();
        let running = self.running()?;
        if let Some(exp) = v["expires_unix"].as_i64() {
            r["publication_seconds_left"] = json!((exp - t).max(0));
            r["renewal_due"] = json!(renewal::due(exp, t));
            r["automatic_renewal"] = self.renew_status(&v, running, t)?;
        }
        let h = self.health();
        r["running"] = json!(running);
        if running {
            r["service"] = json!(h)
        }
        r["state"] = json!(if v["enrolled"] != true {
            "retired"
        } else if v["publication_valid"] != true
            || v["expired_credentials"]
                .as_array()
                .is_some_and(|ns| ns.iter().any(|n| n == &c.name))
        {
            "expired"
        } else if !running {
            "approved_stopped"
        } else if h.state != "ready"
            || h.release_id != m.id()
            || !(0..=8).contains(&t.saturating_sub(h.checked_unix))
            || v["head"]["version"] != h.version
        {
            "unconfirmed"
        } else {
            "ready_local"
        });
        r["membership"] = v;
        Ok(r)
    }
    pub fn history(&self) -> Result<Value> {
        let mut r = json!({"last_attempt":null,"last_success":null,"historical_only":true});
        for (k, f) in [
            ("last_attempt", "last-sample-attempt.json"),
            ("last_success", "last-sample-sent.json"),
        ] {
            let file = self.net().join(f);
            if !exists(&file) {
                continue;
            }
            let row: Value = load(&file)?;
            if row["synthetic_only"] != true || row["request_id"].is_null() {
                return Err(bad("invalid sample history"));
            }
            r[k] = row;
        }
        Ok(r)
    }
    pub fn service_file(&self, out: &Path) -> Result<Value> {
        self.snapshot(&self.config()?)?;
        let prog = self.root.join("cpilot");
        let program = device::path(&prog)?;
        if !self.root.is_absolute()
            || !program
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_. -".contains(&b))
        {
            return Err(bad("invalid service path"));
        }
        let label = format!("org.clusterpilot.node.{}", &sha(program.as_bytes())[..12]);
        let uid = rustix::process::geteuid().as_raw();
        let (name, body) = if cfg!(target_os = "linux") {
            (
                format!("{label}.service"),
                format!(
                    include_str!("node.service.in"),
                    uid = uid,
                    program = program
                ),
            )
        } else {
            if uid == 0 {
                return Err(bad("a LaunchAgent requires a login user"));
            }
            (
                format!("{label}.plist"),
                format!(
                    include_str!("node.plist.in"),
                    label = label,
                    program = program
                ),
            )
        };
        publish(out, body.as_bytes())?;
        Ok(json!({"state":"generated","file":out,"service_name":name,"registered":false}))
    }
}
