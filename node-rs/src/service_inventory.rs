//! Only an authorized read activates the fixed local collector.
//! The collector never receives a command or path from the client.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io::Read,
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub profile: String,
    pub until: i64,
    pub sources: BTreeSet<String>,
}
impl Grant {
    pub fn valid(&self, now: i64) -> bool {
        crate::support::valid_id(&self.profile)
            && self.profile != "sample"
            && self.until > 0
            && self.until <= now + 7 * 86400
            && !self.sources.is_empty()
            && self
                .sources
                .iter()
                .all(|s| matches!(s.as_str(), "systemd" | "compose" | "docker"))
    }
    pub fn read(&self, deadline_ms: i64) -> Option<Report> {
        let start = crate::support::millis();
        let end = deadline_ms.min(self.until.saturating_mul(1000));
        if end <= start || !self.valid(start / 1000) {
            return None;
        }
        let limit = Instant::now() + Duration::from_millis((end - start).min(7000) as u64);
        // Opening the socket is the only trigger. No command, configuration
        // or user data travels from the node to the separate collector.
        let socket = UnixStream::connect("/run/clusterpilot-services.sock").ok()?;
        let report = receive(socket, limit)?;
        let completed = crate::support::millis();
        (completed >= start
            && completed < end
            && report.observed >= start / 1000
            && self.permits(&report, completed / 1000))
        .then_some(report)
    }
    fn permits(&self, r: &Report, now: i64) -> bool {
        self.valid(now)
            && now < self.until
            && self.profile == r.profile
            && r.valid(now)
            && self.sources == r.coverage.iter().map(|s| s.source.clone()).collect()
    }
}
fn receive(mut socket: UnixStream, limit: Instant) -> Option<Report> {
    let mut data = vec![];
    let mut block = [0; 8192];
    loop {
        let left = limit.checked_duration_since(Instant::now())?;
        if socket.set_read_timeout(Some(left)).is_err() {
            // A fast collector may have closed already. Darwin then rejects
            // SO_RCVTIMEO. Drain only bytes already queued, never block.
            socket.set_nonblocking(true).ok()?;
        }
        let size = socket.read(&mut block).ok()?;
        if size == 0 {
            break;
        }
        if data.len() + size > 262144 {
            return None;
        }
        data.extend_from_slice(&block[..size]);
    }
    serde_json::from_slice(&data).ok()
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub profile: String,
    pub observed: i64,
    coverage: Vec<Coverage>,
    items: Vec<Row>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Coverage {
    source: String,
    ok: bool,
    count: usize,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Row {
    source: String,
    scope: String,
    role: String,
    identity: Option<String>,
    instances: u32,
    running: u32,
    state: String,
}
fn name(v: &str) -> bool {
    (1..=96).contains(&v.len())
        && v.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"@._:-".contains(&c))
}
impl Report {
    pub fn valid(&self, now: i64) -> bool {
        let mut sources = BTreeSet::new();
        let mut ids = BTreeSet::new();
        crate::support::valid_id(&self.profile)
            && self.observed <= now
            && self.observed >= now - 75
            && self.items.len() <= 512
            && !self.coverage.is_empty()
            && self.coverage.iter().all(|c| {
                matches!(c.source.as_str(), "systemd" | "compose" | "docker")
                    && sources.insert(&c.source)
                    && (c.ok || c.count == 0)
                    && c.count == self.items.iter().filter(|i| i.source == c.source).count()
            })
            && self.items.iter().all(|i| {
                sources.contains(&i.source)
                    && name(&i.scope)
                    && ids.insert((&i.source, &i.scope, &i.role))
                    && i.identity.as_deref().is_none_or(name)
                    && (1..=4096).contains(&i.instances)
                    && i.running <= i.instances
                    && matches!(
                        i.state.as_str(),
                        "running" | "inactive" | "exited" | "failed" | "other"
                    )
                    && (i.state == "running") == (i.running > 0)
                    && if i.source == "systemd" {
                        i.scope == "system"
                            && i.instances == 1
                            && i.role.ends_with(".service")
                            && i.role.len() <= 96
                            && name(&i.role.replace("\\x", "x"))
                    } else {
                        name(&i.role)
                    }
            })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collector_is_bounded_and_needs_no_request_data() {
        use std::io::Write;
        let (client, mut collector) = UnixStream::pair().unwrap();
        collector
            .write_all(br#"{"profile":"trial","observed":100,"coverage":[],"items":[]}"#)
            .unwrap();
        drop(collector);
        assert_eq!(
            receive(client, Instant::now() + Duration::from_secs(1))
                .unwrap()
                .observed,
            100
        );
        let (client, _idle) = UnixStream::pair().unwrap();
        assert!(receive(client, Instant::now() + Duration::from_millis(10)).is_none());
        let (client, mut collector) = UnixStream::pair().unwrap();
        let writer = std::thread::spawn(move || {
            let _ = collector.write_all(&[b' '; 262145]);
        });
        assert!(receive(client, Instant::now() + Duration::from_secs(1)).is_none());
        writer.join().unwrap();
    }

    #[test]
    fn inventory_is_scoped_fresh_and_minimal() {
        let g: Grant =
            serde_json::from_str(r#"{"profile":"trial","until":200,"sources":["systemd"]}"#)
                .unwrap();
        let mut r:Report=serde_json::from_str(r#"{"profile":"trial","observed":100,"coverage":[{"source":"systemd","ok":true,"count":1}],"items":[{"role":"worker.service","source":"systemd","scope":"system","instances":1,"running":1,"state":"running"}]}"#).unwrap();
        assert!(g.permits(&r, 103));
        assert!(!g.permits(&r, 176));
        r.observed = 190;
        assert!(!g.permits(&r, 200));
        r.profile = "other".into();
        assert!(!g.permits(&r, 191));
        r.profile = g.profile.clone();
        r.coverage[0].count = 0;
        assert!(!g.permits(&r, 191));
        r.coverage[0].count = 1;
        r.items[0].source = "compose".into();
        r.coverage[0].source = "compose".into();
        assert!(!g.permits(&r, 191));
        let mut v = serde_json::to_value(r).unwrap();
        v["items"][0]["command"] = "hidden".into();
        assert!(serde_json::from_value::<Report>(v).is_err());
    }
}
