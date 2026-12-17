//! Automatic proposals use the exact signed parent. Cancellation is not a
//! negative vote. Keep network I/O outside the administrator lock.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Retry {
    last_head: String,
    last_attempt_unix: i64,
    retry_at_unix: i64,
    failures: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    last_failure: String,
}
const FILE: &str = "automatic-renewal.json";
pub fn due(expires: i64, t: i64) -> bool {
    (1..=48 * 3600).contains(&expires.saturating_sub(t))
}
fn delay(n: u8) -> i64 {
    (60 << n.saturating_sub(1).min(9)).min(21600)
}
fn jitter(device: &str, head: &str) -> i64 {
    let digest = sha(format!("{device}:{head}").as_bytes());
    i64::from_str_radix(&digest[..8], 16).unwrap() % 300 + 1
}
fn event(s: &Snapshot, r: &Value, current: &Value) -> Option<(&'static str, Value)> {
    let h = &s.status.head;
    let v = current["head"]["version"].as_u64()?;
    let d = text(&current["head"]["digest"]);
    let end = current["expires_unix"].as_i64()?;
    if v <= h.version || d.is_empty() || d == h.digest || end <= 0 {
        return None;
    }
    let mut name = "automatic_renewal_observed";
    let mut fields = json!({"version":v,"head_digest":d,"expires_unix":end,"previous_digest":h.digest,"extended":end>s.plan.expires_unix});
    if v == h.version + 1 && r["decided"] == current["head"] && end > s.plan.expires_unix {
        fields["approved_by"] = r["approved_by"].clone();
        if r["outcome"] == "committed" && r["approved_by"] == s.status.device {
            name = "automatic_renewal_committed"
        }
        if r["outcome"] == "recovered_previous" {
            name = "automatic_renewal_recovered"
        }
    }
    Some((name, fields))
}
impl App {
    pub fn renew_status(&self, v: &Value, running: bool, t: i64) -> Result<Value> {
        let manager = v["enrolled"] == true
            && v["managers"]
                .as_array()
                .is_some_and(|a| a.contains(&v["device"]));
        let expires = v["expires_unix"]
            .as_i64()
            .ok_or_else(|| bad("missing decision expiry"))?;
        let mut out = json!({});
        let path = self.root.join(FILE);
        let state = if v["publication_valid"] != true || expires <= t {
            "publication_expired_manual_recovery"
        } else if !manager {
            "not_a_current_manager"
        } else {
            let retry = match load::<Retry>(&path) {
                Ok(r) if r.last_head == v["head"]["digest"] => {
                    out = json!(r);
                    Some(r)
                }
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Ok(
                        json!({"state":"renewal_state_unreadable","last_failure":"renewal_state_unreadable"}),
                    );
                }
                _ => None,
            };
            if !running {
                "manager_service_stopped"
            } else if !due(expires, t) {
                "waiting_for_renewal_window"
            } else {
                match lock(&self.root.join("proposal.lock")) {
                    Err(e) if busy(&e) => "proposal_in_progress",
                    Err(e) => return Err(e),
                    Ok(_) => match retry {
                        Some(r) if r.retry_at_unix > t => "retry_scheduled",
                        Some(r) if r.failures > 0 => "retry_due",
                        _ => "eligible_on_service_tick",
                    },
                }
            }
        };
        out["state"] = json!(state);
        Ok(out)
    }
    fn renew(&self, s: &Snapshot, cancel: &AtomicBool) -> Result<()> {
        let start = now();
        let h = &s.status.head;
        if !s.manager()
            || !s.status.enrolled
            || !s.status.publication_valid
            || !due(s.plan.expires_unix, start)
            || h.version == 0
            || h.digest.is_empty()
        {
            return Ok(());
        }
        let path = self.root.join(FILE);
        let mut retry = match load::<Retry>(&path) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Retry::default(),
            Err(_) => {
                fs::rename(
                    &path,
                    self.root.join(format!("{FILE}.corrupt-{}", nonce()?)),
                )?;
                sync(&self.root)?;
                Retry {
                    last_failure: "state_reset_after_corruption".into(),
                    ..Default::default()
                }
            }
        };
        if retry.last_head != h.digest {
            let reset =
                retry.last_head.is_empty() && retry.last_failure == "state_reset_after_corruption";
            retry = Retry {
                last_head: h.digest.clone(),
                retry_at_unix: start + jitter(&s.status.device, &h.digest),
                ..Default::default()
            };
            if reset {
                retry.last_failure = "state_reset_after_corruption".into()
            }
            return save(&path, &retry);
        }
        if retry.retry_at_unix > start {
            return Ok(());
        }
        let _proposal = match lock(&self.root.join("admin.lock"))
            .and_then(|_admin| lock(&self.root.join("proposal.lock")))
        {
            Ok(f) => f,
            Err(e) if busy(&e) => {
                retry.last_failure = "maintenance_busy".into();
                retry.retry_at_unix = start + 60;
                return save(&path, &retry);
            }
            Err(e) => {
                retry.failures = retry.failures.saturating_add(1);
                retry.last_failure = "renewal_attempt_failed".into();
                retry.last_attempt_unix = start;
                retry.retry_at_unix = start + delay(retry.failures);
                save(&path, &retry)?;
                return Err(e);
            }
        };
        let result = self.invoke(
            &self.net(),
            "auto-renew",
            &[&h.version.to_string(), &h.digest],
            Some(cancel),
            s.plan.expires_unix.saturating_sub(now()).max(0) as u64,
        );
        if cancel.load(Ordering::Acquire) {
            return Ok(());
        }
        let status = self.invoke(&self.net(), "status", &[], Some(cancel), 12);
        if cancel.load(Ordering::Acquire) {
            return Ok(());
        }
        let r = result.as_ref().unwrap_or(&Value::Null);
        if let Ok(v) = &status
            && let Some((name, fields)) = event(s, r, v)
        {
            self.audit(name, &fields)?;
            remove(&path)?;
            return sync(&self.root);
        }
        retry.failures = retry.failures.saturating_add(1);
        retry.last_attempt_unix = start;
        retry.retry_at_unix = now() + delay(retry.failures);
        retry.last_failure = if r["outcome"] == "manual_recovery_required" {
            "manual_recovery_required"
        } else if result
            .as_ref()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::TimedOut)
        {
            "operation_timed_out"
        } else if result.is_err() {
            "proposal_or_quorum_failed"
        } else if status.is_err() {
            "decision_readback_failed"
        } else {
            "decision_not_advanced"
        }
        .into();
        save(&path, &retry)
    }
}
#[derive(Default)]
pub struct Timer {
    worker: Option<(Arc<AtomicBool>, std::thread::JoinHandle<()>)>,
    next: Option<Instant>,
}
impl Timer {
    pub fn tick(&mut self, a: &App, s: &Snapshot) {
        if !s.manager() || !due(s.plan.expires_unix, now()) {
            return;
        }
        let t = Instant::now();
        if t < *self.next.get_or_insert(t + Duration::from_secs(1))
            || self.worker.as_ref().is_some_and(|(_, h)| !h.is_finished())
        {
            return;
        }
        self.next = Some(t + Duration::from_secs(60));
        self.finish();
        let (app, snap) = (a.clone(), s.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let worker = std::thread::spawn(move || {
            if app.renew(&snap, &flag).is_err() {
                let _ = app.audit(
                    "automatic_renewal_unconfirmed",
                    &json!({"version":snap.status.head.version}),
                );
            }
        });
        self.worker = Some((cancel, worker))
    }
    pub fn finish(&mut self) {
        if let Some((cancel, h)) = self.worker.take() {
            cancel.store(true, Ordering::Release);
            let _ = h.join();
        }
    }
}
impl Drop for Timer {
    fn drop(&mut self) {
        self.finish()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jitter_and_backoff() {
        assert!(due(172801, 1));
        assert!(!due(172802, 1));
        assert!(!due(1, 1));
        assert_eq!(
            [0, 1, 2, 8, 20, 255].map(delay),
            [60, 60, 120, 7680, 21600, 21600]
        );
        assert!((1..=300).contains(&jitter("one", "head")));
    }
    #[test]
    #[ignore = "invoked with a private, signed cluster by automatic_renewal.py"]
    fn quorum() {
        let root = PathBuf::from(std::env::var_os("CPILOT_RENEWAL_TEST_ROOT").unwrap());
        let a = App {
            bin: root.join("bin"),
            root,
        };
        let snapshot: Snapshot = serde_json::from_value(a.call("snapshot", &[]).unwrap()).unwrap();
        let retry = a.root.join(FILE);
        let flag = AtomicBool::new(false);
        a.renew(&snapshot, &flag).unwrap();
        let mut r: Retry = load(&retry).unwrap();
        r.retry_at_unix = 0;
        save(&retry, &r).unwrap();
        a.renew(&snapshot, &flag).unwrap();
        let status = a.call("status", &[]).unwrap();
        if std::env::var_os("CP_EXPECT_QUORUM").is_some() {
            assert_eq!(status["head"]["version"], 2);
            assert!(!retry.exists());
            assert!(
                fs::read_to_string(a.root.join("events.jsonl"))
                    .unwrap()
                    .contains("automatic_renewal_committed")
            );
        } else {
            assert_eq!(status["head"]["version"], 1);
            let r: Retry = load(&retry).unwrap();
            assert_eq!(r.failures, 1);
            assert_eq!(r.last_failure, "proposal_or_quorum_failed");
        }
    }
}
