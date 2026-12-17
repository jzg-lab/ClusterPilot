use super::*;
use crate::policy::Signed;
use std::io::{Seek, SeekFrom};
const FEED: &str = "/var/lib/clusterpilot-device-feed/current.signed";
const WEEK: i64 = 604800;
const LIMIT: u64 = 2 << 20;
fn account(name: &str) -> io::Result<(u32, u32)> {
    let db = fs::read_to_string("/etc/passwd")?;
    let mut entries = db
        .lines()
        .map(|s| s.split(':').collect::<Vec<_>>())
        .filter(|row| row.len() >= 4 && row[0] == name);
    let row = entries.next().ok_or_else(invalid)?;
    check(entries.next().is_none())?;
    Ok((
        row[2].parse().map_err(|_| invalid())?,
        row[3].parse().map_err(|_| invalid())?,
    ))
}
pub async fn publish(args: &[String]) -> io::Result<()> {
    restrict();
    let uid = rustix::process::geteuid().as_raw();
    check(uid != 0 && uid == account("cp-device-signer")?.0)?;
    let group = account("cp-controller")?.1;
    let root = Path::new("/var/lib/clusterpilot-device-authority");
    let path = Path::new(FEED);
    let feed = path.parent().unwrap();
    for (dir, mode) in [(root, 0o700), (feed, 0o2750)] {
        let m = dir.symlink_metadata()?;
        check(
            m.is_dir() && m.uid() == uid && m.mode() & 0o7777 == mode && dir.canonicalize()? == dir,
        )?
    }
    check(feed.metadata()?.gid() == group)?;
    let _lock = lock(root)?;
    let store = root.join("authority");
    let mut cmd = vec!["renew".into(), as_str(&store)?.into()];
    if let [action, id, version] = args
        && action == "retire"
        && matches!(id.as_str(), "B" | "C")
        && version.parse::<u64>().is_ok_and(|v| v > 0)
    {
        cmd[0] = "retire".into();
        cmd.extend([id.clone(), version.clone()])
    } else {
        check(args.is_empty())?
    }
    let status = crate::device_command(&cmd).await.map_err(|_| invalid())?;
    let src = store.join("current.signed");
    let meta = src.symlink_metadata()?;
    check(meta.uid() == uid && meta.mode() & 0o077 == 0)?;
    let data = read(&src, 65536)?;
    let signed: Signed = serde_json::from_slice(&data)?;
    let r = signed.body.roster;
    check(
        status["stage"] == "verified"
            && status["version"] == r.version
            && status["expires_unix"] == r.expires_unix,
    )?;
    let exists = match path.symlink_metadata() {
        Ok(m) => {
            check(
                m.is_file()
                    && m.uid() == uid
                    && m.gid() == group
                    && m.nlink() == 1
                    && m.mode() & 0o777 == 0o640,
            )?;
            read(path, 65536)? == data
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    if !exists {
        atomic(path, &data, 0o640)?
    }
    println!(
        "verified device roster {} valid until {} members {} routes {}",
        r.version,
        r.expires_unix,
        r.devices.len(),
        r.routes.len()
    );
    Ok(())
}
fn audit_tail(path: &Path) -> io::Result<Vec<u8>> {
    let mut f = file(path)?;
    let tail = f.metadata()?.len() > LIMIT;
    if tail {
        f.seek(SeekFrom::End(-(LIMIT as i64)))?;
    }
    let mut raw = vec![];
    f.take(LIMIT + 1).read_to_end(&mut raw)?;
    check(raw.len() <= LIMIT as usize)?;
    if tail {
        let end = raw.iter().position(|v| *v == b'\n').ok_or_else(invalid)?;
        raw.drain(..=end);
    }
    Ok(raw)
}
#[derive(Serialize)]
struct Recipient {
    node: String,
    confirmed: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    observed_at_ms: i64,
    version: u64,
    recipients: Vec<Recipient>,
    route_listed: bool,
    device_until_ms: i64,
    withdraw: bool,
    window_confirmed: bool,
    window_until_ms: i64,
}
fn snapshot(raw: &[u8], audit: &[u8], cfg: &Value, t: i64) -> io::Result<Receipt> {
    let scope = json!({"node":"C","version":3,"source":"B","agent":"observer","read_hostname":true,"read_resources":true});
    let mut withdrawn = scope.clone();
    withdrawn["withdraw"] = json!(true);
    let plan = cfg["read_windows"].as_array().ok_or_else(invalid)?;
    check(
        plan.len() == 1
            && (plan[0] == scope || plan[0] == withdrawn)
            && cfg["device_roster"] == json!({"file":FEED,"recipients":["C","B"]}),
    )?;
    let r = serde_json::from_slice::<Signed>(raw)?.body.roster;
    let allowed = !r.routes.is_empty();
    check(
        r.network == "clusterpilot-server-reads-v1"
            && (!allowed
                || json!(r.routes)
                    == json!([{"source":"B","target":"C","service":"node-read-v1"}]))
            && r.version > 0
            && r.version < 1 << 53
            && r.issued_unix > 0
            && r.issued_unix <= t / 1000
            && (1..=WEEK).contains(&r.expires_unix.saturating_sub(r.issued_unix)),
    )?;
    let mut seen = BTreeSet::new();
    let mut end = r.expires_unix;
    for d in r.devices {
        check(matches!(d.id.as_str(), "B" | "C") && seen.insert(d.id) && d.expires_unix > 0)?;
        end = end.min(d.expires_unix)
    }
    check(!allowed || seen.len() == 2)?;
    let mut entries = BTreeMap::new();
    for line in audit.split_inclusive(|b| *b == b'\n') {
        if !line.ends_with(b"\n") {
            continue;
        }
        let row: Value = serde_json::from_slice(line)?;
        check(row.is_object())?;
        let node = text(&row["node"]);
        let act = text(&row["action"]);
        if !matches!(node, "B" | "C")
            || !matches!(act, "device_roster" | "read_window")
            || row["source"] != "A"
            || row["agent"] != "controller"
        {
            continue;
        }
        let id = text(&row["request_id"]);
        check(
            id.len() == 32
                && id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && date(&row["at"])
                    .is_some_and(|d| d.unix_timestamp_nanos() / 1000000 <= i128::from(t) + 1000),
        )?;
        entries.insert((node.to_owned(), act.to_owned()), row);
    }
    let mut recipients = vec![];
    for id in ["B", "C"] {
        let want =
            json!({"node":id,"version":r.version,"expires_unix":r.expires_unix,"sha256":sha(raw)});
        let confirmed = entries
            .get(&(id.to_owned(), "device_roster".into()))
            .is_some_and(|v| v["result"] == "ok" && v["device_roster"] == want);
        recipients.push(Recipient {
            node: id.into(),
            confirmed,
        })
    }
    let e = entries
        .get(&("C".into(), "read_window".into()))
        .unwrap_or(&Value::Null);
    let report = &e["read_window"];
    let withdraw = plan[0] == withdrawn;
    let ack = e["result"] == "ok"
        && report["result"] == "ok"
        && report["scope"] == scope
        && report.get("withdraw").is_none_or(Value::is_boolean)
        && report["withdraw"].as_bool().unwrap_or(false) == withdraw
        && e["request_id"] == report["confirmed_id"]
        && e["request_id"] == report["attempt_id"];
    let window = if ack {
        let until = report
            .get("read_until_unix")
            .map_or(Some(0), Value::as_i64)
            .ok_or_else(invalid)?;
        let at = report["confirmed_unix"].as_i64().ok_or_else(invalid)?;
        check(
            at > 0
                && at <= t / 1000
                && if withdraw {
                    until == 0
                } else {
                    until.checked_sub(at) == Some(WEEK)
                },
        )?;
        until
    } else {
        0
    };
    Ok(Receipt {
        observed_at_ms: t,
        version: r.version,
        recipients,
        route_listed: allowed,
        device_until_ms: end * 1000,
        withdraw,
        window_confirmed: ack,
        window_until_ms: window * 1000,
    })
}
fn update(dest: &Path) -> io::Result<()> {
    let settings = std::env::current_exe()?.with_file_name("settings.json");
    let roster = Path::new(FEED);
    let data = read(roster, 65536)?;
    let cfg = read(&settings, 65536)?;
    let audit = audit_tail(Path::new("/var/lib/clusterpilot-controller/audit.jsonl"))?;
    let result = snapshot(&data, &audit, &serde_json::from_slice(&cfg)?, millis())?;
    check(read(roster, 65536)? == data && read(&settings, 65536)? == cfg)?;
    atomic(dest, &serde_json::to_vec(&result)?, 0o644)
}
pub async fn status(args: &[String]) -> io::Result<()> {
    restrict();
    check(
        args.is_empty()
            && !root()
            && account("cp-controller")?.0 == rustix::process::geteuid().as_raw(),
    )?;
    let dest = Path::new("/run/clusterpilot-read-status/status.json");
    loop {
        if update(dest).is_err() {
            remove(dest)?
        }
        sleep(Duration::from_secs(10)).await
    }
}
