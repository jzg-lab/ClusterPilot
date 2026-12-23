//! The target can return a short-lived, locally published summary only.
//! It never receives a command, path, raw unit data or Docker credentials.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs::File, io::Read};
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
    pub fn read(&self, now: i64) -> Option<Report> {
        let file = File::open("/run/clusterpilot-services/summary.json").ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        let mut data = vec![];
        file.take(262145).read_to_end(&mut data).ok()?;
        if data.len() > 262144 {
            return None;
        }
        let r: Report = serde_json::from_slice(&data).ok()?;
        (self.permits(&r, now)).then_some(r)
    }
    fn permits(&self, r: &Report, now: i64) -> bool {
        self.valid(now)
            && now < self.until
            && self.profile == r.profile
            && r.valid(now)
            && self.sources == r.coverage.iter().map(|s| s.source.clone()).collect()
    }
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
