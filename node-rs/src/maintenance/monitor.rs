use super::source::{Snapshot, commitment};
use super::*;
const BASE: &str = "/opt/clusterpilot-admission";
const STATE: &str = "/var/lib/clusterpilot-admission-monitor";
const UNIT: &str = "clusterpilot-admission-publisher.service";
const MARKER: &str = "/run/clusterpilot-admission-publisher/state.json";
fn choice(
    p: &Policy,
    expected: &str,
    proof: Option<(&str, i64)>,
    t: i64,
    blocked: bool,
) -> &'static str {
    if blocked || t < p.issued_unix || proof.is_some_and(|(digest, _)| digest != expected) {
        "blocked"
    } else if t >= p.expires_unix || p.members.iter().any(|m| m.expiry_unix <= t) {
        "expired"
    } else if proof
        .is_some_and(|(_, stamp)| (t - 20..=t).contains(&stamp) && stamp >= p.issued_unix + 86400)
    {
        "renew"
    } else {
        "retain"
    }
}
async fn proof() -> Option<(String, i64)> {
    let data = read(
        Path::new("/run/clusterpilot-web/admission-proof.json"),
        8192,
    )
    .ok()?;
    let raw = run(
        &Path::new(BASE).join("clusterpilot-links"),
        &["proof"],
        &data,
        15,
    )
    .await
    .ok()?;
    let (digest, stamp) = std::str::from_utf8(&raw).ok()?.trim().split_once(' ')?;
    Some((digest.into(), stamp.parse().ok()?))
}
async fn verify(action: &str, args: &[&str], data: &[u8]) -> io::Result<Value> {
    let mut cmd = vec![action, "/var/lib/clusterpilot-admission-monitor/signer"];
    cmd.extend(args);
    Ok(serde_json::from_slice(
        &run(
            &Path::new(BASE).join("clusterpilot-membership"),
            &cmd,
            data,
            15,
        )
        .await?,
    )?)
}
fn latest() -> io::Result<(Policy, Vec<u8>)> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ring::signature::{ED25519, UnparsedPublicKey};
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Signed {
        policy: Policy,
        signature: String,
    }
    let signer = Path::new(STATE).join("signer");
    let v = small(&signer.join("floor.json"))?
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(invalid)?;
    let raw = read(&signer.join(format!("{v:020}.signed")), 8192)?;
    let record: Signed = serde_json::from_slice(&raw)?;
    check(v == record.policy.version)?;
    let public =
        String::from_utf8(read(&signer.join("public.key"), 256)?).map_err(|_| invalid())?;
    let key = crate::state_io::key(public.trim()).map_err(|_| invalid())?;
    let sig = STANDARD.decode(&record.signature).map_err(|_| invalid())?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&record.policy.message().map_err(|_| invalid())?, &sig)
        .map_err(|_| invalid())?;
    Ok((record.policy, raw))
}
async fn initialize(network: &str) -> io::Result<()> {
    let mut raw = vec![];
    io::stdin().take(8193).read_to_end(&mut raw)?;
    check(raw.len() <= 8192)?;
    let data: Snapshot = serde_json::from_slice(&raw)?;
    let live = proof().await.ok_or_else(invalid)?;
    let t = now();
    check(
        (t - 60..=t).contains(&data.observed_unix)
            && data.members.len() == 2
            && live.0 == commitment(&data.members)?
            && (t - 20..=t).contains(&live.1),
    )?;
    let root = Path::new(STATE);
    for name in ["signer", "approved.json", "blocked", "current.signed"] {
        check(
            matches!(root.join(name).symlink_metadata(),Err(e)if e.kind()==io::ErrorKind::NotFound),
        )?
    }
    let issued = data.observed_unix.min(live.1);
    let p = Policy {
        network: network.into(),
        version: 1,
        issued_unix: issued,
        expires_unix: issued + 604800,
        members: data.members,
    };
    p.check(network, t).map_err(|_| invalid())?;
    verify("keygen", &[network], &[]).await?;
    let approval = root.join("approved.json");
    atomic(&approval, &serde_json::to_vec(&json!(p))?, 0o600)?;
    check(verify("sign", &[as_str(&approval)?], &[]).await?["version"] == 1)?;
    atomic(&root.join("current.signed"), &latest()?.1, 0o600)
}
async fn online(p: &Policy) -> io::Result<&'static str> {
    let marker = Path::new(MARKER);
    let s = small(marker)?;
    let t = now();
    check(
        s["version"] == p.version
            && s["active_members"] == p.members.len()
            && s["observed_unix"]
                .as_i64()
                .is_some_and(|n| (t - 9..=t).contains(&n))
            && s["stop_unix"].as_i64().is_some_and(|n| n > t),
    )?;
    let conf = small(&Path::new(STATE).join("publisher.json"))?;
    let endpoint = format!("{}:{}", text(&conf["relay"]), conf["port"]);
    let uid = marker.symlink_metadata()?.uid();
    check(!matches!(uid, 0 | 65534) && marker.parent().unwrap().symlink_metadata()?.uid() == uid)?;
    let sockets = run(Path::new("ss"), &["-tnHe", "state", "established"], &[], 15).await?;
    let occupant = format!("uid:{uid}");
    Ok(
        if String::from_utf8_lossy(&sockets).lines().any(|line| {
            line.split_whitespace().any(|f| f == endpoint)
                && line.split_whitespace().any(|f| f == occupant)
        }) {
            "running"
        } else {
            "unreachable"
        },
    )
}
async fn service(action: &str) -> io::Result<()> {
    run(Path::new("systemctl"), &[action, UNIT], &[], 15).await?;
    Ok(())
}
fn status(p: &Policy, state: &str) -> io::Result<()> {
    let data = json!({"observedAtMs":millis(),"expiresAtMs":p.expires_unix*1000,"generation":p.version,"state":state});
    atomic(
        Path::new("/run/clusterpilot-admission-monitor/status.json"),
        &serde_json::to_vec(&data)?,
        0o644,
    )
}
async fn tick() -> io::Result<()> {
    let dir = Path::new(STATE);
    let marker = dir.join("blocked");
    let approved: Policy = serde_json::from_slice(&read(&dir.join("approved.json"), 8192)?)?;
    let (mut p, mut raw) = latest()?;
    check(p.network == approved.network && p.members == approved.members)?;
    let seen = proof().await;
    let t = now();
    let stopped = marker.try_exists()?;
    let choice = choice(
        &p,
        &commitment(&approved.members)?,
        seen.as_ref().map(|(d, t)| (d.as_str(), *t)),
        t,
        stopped,
    );
    match choice {
        "expired" | "blocked" => {
            if !stopped {
                atomic(
                    &marker,
                    &serde_json::to_vec(&json!({"reason":choice,"version":p.version,"at":t}))?,
                    0o600,
                )?
            }
            service("stop").await?;
            return status(&p, text(&small(&marker)?["reason"]));
        }
        "renew" => {
            let feedback = verify("latest", &[], &[]).await?;
            let input =
                json!({"observed_unix":seen.ok_or_else(invalid)?.1,"members":approved.members});
            verify(
                "renew",
                &[text(&feedback["digest"])],
                &serde_json::to_vec(&input)?,
            )
            .await?;
            (p, raw) = latest()?;
            check(p.network == approved.network && p.members == approved.members)?;
        }
        _ => {}
    }
    let target = dir.join("current.signed");
    if read(&target, 8192).ok().as_ref() != Some(&raw) {
        atomic(&target, &raw, 0o600)?
    }
    let state = online(&p).await.unwrap_or("pending");
    if state == "pending" {
        service("restart").await?
    }
    status(&p, state)
}
// The release operator checks the same verified state as the daemon. These
// checks never renew, sign, write a marker or restart the publisher.
async fn validate(activation: bool) -> io::Result<()> {
    let root = Path::new(STATE);
    private(root)?;
    let (p, raw) = latest()?;
    let approved: Policy = serde_json::from_slice(&read(&root.join("approved.json"), 8192)?)?;
    let t = now();
    p.check(&approved.network, t).map_err(|_| invalid())?;
    check(
        p.members == approved.members
            && !root.join("blocked").try_exists()?
            && read(&root.join("current.signed"), 8192)? == raw
            && verify("latest", &[], &[]).await?["version"] == p.version,
    )?;
    if activation {
        let (digest, stamp) = proof().await.ok_or_else(invalid)?;
        check((t - 20..=t).contains(&stamp) && digest == commitment(&p.members)?)?;
    } else {
        let status = small(Path::new("/run/clusterpilot-admission-monitor/status.json"))?;
        check(
            online(&p).await? == "running"
                && status["state"] == "running"
                && status["generation"] == p.version
                && status["observedAtMs"]
                    .as_i64()
                    .is_some_and(|s| (0..40000).contains(&millis().saturating_sub(s))),
        )?;
    }
    println!("{}", json!({"version":p.version,"members":p.members.len()}));
    Ok(())
}
pub async fn monitor(args: &[String]) -> io::Result<()> {
    restrict();
    check(root() && std::env::current_exe()?.parent() == Some(Path::new(BASE)))?;
    if let [cmd, network] = args
        && cmd == "initialize"
    {
        return initialize(network).await;
    }
    if let [action] = args {
        return match action.as_str() {
            "preflight" => validate(true).await,
            "verify" => validate(false).await,
            _ => Err(invalid()),
        };
    }
    check(args.is_empty())?;
    loop {
        if tick().await.is_err() {
            eprintln!("review standby publisher and signed state")
        }
        sleep(Duration::from_secs(10)).await
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renewal_requires_recent_matching_evidence() {
        let p = Policy {
            network: "lab".into(),
            issued_unix: 1,
            expires_unix: 604801,
            version: 1,
            members: vec![],
        };
        assert_eq!(choice(&p, "a", None, 90000, false), "retain");
        assert_eq!(choice(&p, "a", Some(("a", 89900)), 90000, false), "retain");
        assert_eq!(choice(&p, "a", Some(("a", 90000)), 90000, false), "renew");
        assert_eq!(choice(&p, "a", Some(("b", 90000)), 90000, false), "blocked");
        assert_eq!(choice(&p, "a", Some(("a", 90000)), 90000, true), "blocked");
        assert_eq!(choice(&p, "a", None, 604801, false), "expired");
        assert_eq!(choice(&p, "a", None, 0, false), "blocked");
    }
}
