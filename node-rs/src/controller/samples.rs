use super::*;
use time::OffsetDateTime;

pub fn fresh(at: &Value, past_only: bool) -> bool {
    let Some(when) = date(at) else { return false };
    let age = (OffsetDateTime::now_utc() - when).whole_milliseconds();
    (if past_only { 0 } else { -10_000 }..120_000).contains(&age)
}
pub fn valid_revision(v: &Value) -> bool {
    let c = text(&v["commit"]);
    if !matches!(c.len(), 40 | 64)
        || !c
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || c.trim_matches('0').is_empty()
    {
        return false;
    }
    match v.get("branch") {
        Some(Value::Null) => true,
        Some(Value::String(n)) => {
            n.len() <= 240
                && !n.ends_with('.')
                && !n.contains("..")
                && !n.contains("@{")
                && !n.contains(['~', '^', ':', '?', '*', '[', '\\'])
                && !n.chars().any(|ch| {
                    ch.is_control()
                        || ch.is_whitespace()
                        || matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                })
                && n.split('/')
                    .all(|p| !p.is_empty() && !p.starts_with('.') && !p.ends_with(".lock"))
        }
        _ => false,
    }
}
const CAPACITY: &[&str] = &[
    "os",
    "arch",
    "cpu_threads",
    "memory_total_bytes",
    "memory_available_bytes",
    "disk_total_bytes",
    "disk_available_bytes",
];
pub fn valid_capacity(c: &Value) -> bool {
    valid_id(text(&c["os"]))&&valid_id(text(&c["arch"]))&&c["cpu_threads"].as_u64().is_some_and(|n|n>0&&n<=u32::MAX as u64)
    &&["disk","memory"].iter().all(|p|matches!((c[format!("{p}_total_bytes")].as_u64(),c[format!("{p}_available_bytes")].as_u64()),(Some(total),Some(avail)) if total>0&&avail<=total))
}
pub fn process(e: &mut Value, result: std::result::Result<(u16, Value), endpoint::Failure>) -> u16 {
    let (code, v) = match result {
        Ok(pair) => pair,
        Err((err, phase)) => return set(e, 502, err, phase),
    };
    let matched = v["request_id"] == e["request_id"];
    let why = if matched { text(&v["error"]) } else { "" };
    match (code, why) {
        (401, _) => return set(e, 502, "service_identity_error", ""),
        (403, "read_window_missing" | "read_window_withdrawn" | "read_window_expired") => {
            return set(e, 403, why, "authorization");
        }
        (403, _) => return set(e, 403, "forbidden", ""),
        (408, "request_expired") => return set(e, 504, why, "before_execution"),
        (400, "invalid_deadline") => return set(e, 502, "node_error", "invalid_deadline"),
        (503, "clock_uncertain" | "read_window_unavailable") => {
            return set(e, 503, why, "authorization");
        }
        (
            503,
            "project_unavailable"
            | "project_changing"
            | "project_unsupported"
            | "project_access_denied",
        ) if e["action"] == "project_revision" => return set(e, 503, why, "checkout"),
        (503, "audit_unavailable") if e["action"] == "project_revision" => {
            return set(e, 502, "node_error", "target_audit");
        }
        (200, "") if matched && date(&v["sampled_at"]).is_some() => {}
        _ => return set(e, 502, "node_error", ""),
    }
    match text(&e["action"]) {
        "hostname" if !text(&v["hostname"]).is_empty() => e["hostname"] = v["hostname"].clone(),
        "services"
            if e["node"] == v["node"]
                && fresh(&v["sampled_at"], false)
                && serde_json::from_value::<crate::service_inventory::Report>(
                    v["services"].clone(),
                )
                .is_ok_and(|r| r.valid(crate::now())) =>
        {
            e["observed"] = v["services"]["observed"].clone();
            e["services"] = v["services"].clone();
        }
        "resources"
            if fresh(&v["sampled_at"], false)
                && valid_capacity(&v["resources"])
                && v.get("node").is_none_or(|n| *n == e["node"]) =>
        {
            e["resources"] = pick(&v["resources"], CAPACITY)
        }
        "project_revision"
            if e["node"] == v["node"]
                && e["project"] == v["project"]
                && valid_revision(&v["revision"])
                && fresh(&v["sampled_at"], false) =>
        {
            e["revision"] = pick(&v["revision"], &["branch", "commit"])
        }
        _ => return set(e, 502, "node_error", ""),
    }
    e["sampled_at"] = v["sampled_at"].clone();
    set(e, 200, "ok", "")
}
pub fn set(e: &mut Value, status: u16, result: &str, phase: &str) -> u16 {
    e["result"] = json!(result);
    if !phase.is_empty() {
        e["failure_phase"] = json!(phase)
    }
    status
}
#[derive(Default)]
pub struct Requirements {
    cpu: u64,
    memory: u64,
    disk: u64,
    arch: String,
    os: String,
}
impl Requirements {
    pub fn parse(raw: &str) -> Option<Self> {
        let mut seen = BTreeSet::new();
        let mut q = Self::default();
        for part in raw.split('&').filter(|s| !s.is_empty()) {
            let (k, v) = part.split_once('=')?;
            if !seen.insert(k) {
                return None;
            }
            let num = || {
                v.bytes()
                    .all(|b| b.is_ascii_digit())
                    .then(|| v.parse::<u32>().ok().map(u64::from))
                    .flatten()
            };
            match k {
                "cpu_threads" => q.cpu = num()?,
                "memory_mib" => q.memory = num()? << 20,
                "disk_mib" => q.disk = num()? << 20,
                "arch" if valid_id(v) => q.arch = v.into(),
                "os" if valid_id(v) => q.os = v.into(),
                _ => return None,
            }
        }
        Some(q)
    }
    pub(crate) fn shortfall(&self, c: &Value) -> &'static str {
        if !self.os.is_empty() && c["os"] != self.os {
            "os"
        } else if !self.arch.is_empty() && c["arch"] != self.arch {
            "arch"
        } else if self.disk > c["disk_available_bytes"].as_u64().unwrap() {
            "disk"
        } else if self.memory > c["memory_available_bytes"].as_u64().unwrap() {
            "memory"
        } else if self.cpu > c["cpu_threads"].as_u64().unwrap() {
            "cpu"
        } else {
            "fits"
        }
    }
    pub fn assess(&self, node: &str, event: Option<&Value>) -> Value {
        let mut row = json!({"node":node,"reason":"not_sampled"});
        let Some(e) = event else { return row };
        row["request_id"] = e["request_id"].clone();
        let c = &e["resources"];
        row["reason"] = if e["result"] != "ok" {
            e["result"].clone()
        } else if !fresh(&e["at"], true) || !fresh(&e["sampled_at"], false) || !valid_capacity(c) {
            json!("stale")
        } else {
            row["resources"] = pick(c, CAPACITY);
            row["sampled_at"] = e["sampled_at"].clone();
            json!(self.shortfall(c))
        };
        row
    }
}
