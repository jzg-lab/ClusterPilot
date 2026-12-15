//! Optional diagnostic only. A fixed synthetic sample, never a service call.
//! A target may allow one verified member at a time for up to ten minutes.
use super::*;
use ring::rand::{SecureRandom, SystemRandom};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Query {
    head: Head,
    request_id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    query: Query,
    source: String,
    target: String,
    at_unix: i64,
    signature: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    source: String,
    public: String,
    target: String,
    start: i64,
    end: i64,
}

fn bound(p: &Plan, id: &str, now: i64) -> Result<i64> {
    let d = p.device(id)?;
    let expiry = d
        .credential
        .as_ref()
        .map_or(if p.publisher(id) { p.expires_unix } else { 0 }, |m| {
            m.expiry_unix
        });
    if expiry <= now {
        return Err(bad("no live mesh grant"));
    }
    Ok(expiry.min(p.expires_unix))
}

pub(super) fn allow(dir: &Path, from: &str, seconds: &str) -> Result<Value> {
    let s = Store::open(dir)?;
    let path = dir.join("sample-grant.json");
    if seconds == "0" {
        if path.try_exists()? {
            let grant: Grant = decode(&path)?;
            if grant.source != from {
                return Err(bad("different sample source"));
            }
            std::fs::remove_file(path)?;
            std::fs::File::open(dir)?.sync_all()?;
        }
        return Ok(json!({"allowed":false}));
    }
    let n = seconds
        .parse::<i64>()
        .ok()
        .filter(|v| (1..=600).contains(v))
        .ok_or_else(|| bad("sample duration must be 0 to 600"))?;
    let p = s.participant()?;
    let start = crate::now();
    p.live(start)?;
    if from == s.local.id {
        return Err(bad("expected another device"));
    }
    let end = (start + n)
        .min(bound(p, from, start)?)
        .min(bound(p, &s.local.id, start)?);
    let grant = Grant {
        source: from.to_owned(),
        public: p.device(from)?.public.clone(),
        target: s.local.public.clone(),
        start,
        end,
    };
    write_json(&path, &grant)?;
    Ok(json!({"allowed":true,"source":from,"expires_unix":end,"synthetic_only":true}))
}

fn record(dir: &Path, side: &str, r: &Receipt) -> Result<Value> {
    let event = json!({"request_id":r.query.request_id,"head":r.query.head,"source":r.source,
        "target":r.target,"at_unix":r.at_unix,"synthetic_only":true,"value":"clusterpilot-network-ok"});
    write_json(&dir.join(format!("last-sample-{side}.json")), &event)?;
    Ok(event)
}

pub(super) fn answer(s: &Store, from: &str, q: Query) -> Result<Reply> {
    let p = s.participant()?;
    let now = crate::now();
    p.live(now)?;
    if q.head != Head::of(p)? || key(&q.request_id).is_err() {
        return Err(bad("invalid sample"));
    }
    let Ok(g) = decode::<Grant>(&s.path.join("sample-grant.json")) else {
        return Ok(Reply::Denied);
    };
    if g.source != from
        || g.public != p.device(from)?.public
        || g.target != s.local.public
        || now < g.start
        || now >= g.end
        || g.end.saturating_sub(g.start) > 600
        || bound(p, from, now).is_err()
        || bound(p, &s.local.id, now).is_err()
    {
        return Ok(Reply::Denied);
    }
    let signature = s
        .local
        .sign("synthetic-sample", &(&q, from, &s.local.id, now))?;
    let receipt = Receipt {
        query: q,
        source: from.to_owned(),
        target: s.local.id.clone(),
        at_unix: now,
        signature,
    };
    record(&s.path, "received", &receipt)?;
    Ok(Reply::Sample(receipt))
}

pub(super) async fn read_sample(dir: &Path, to: &str) -> Result<Value> {
    let ctx = Context::new(&Store::open(dir)?)?;
    let p = &ctx.plan;
    let now = crate::now();
    p.live(now)?;
    bound(p, to, now)?;
    bound(p, &ctx.local.id, now)?;
    if to == ctx.local.id {
        return Err(bad("expected another device"));
    }
    let mut random = [0u8; 32];
    SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| bad("randomness unavailable"))?;
    let query = Query {
        head: Head::of(p)?,
        request_id: STANDARD.encode(random),
    };
    // Persist the attempt before sending. A lost reply must never turn a
    // previous success into evidence for this request.
    let attempt = dir.join("last-sample-attempt.json");
    let report = |outcome: &str| {
        write_json(
            &attempt,
            &json!({"request_id":query.request_id,"head":query.head,"target":to,
                    "started_unix":now,"outcome":outcome,"synthetic_only":true}),
        )
    };
    report("unconfirmed")?;
    let mut replies = ctx
        .exchange(vec![to.to_owned()], Request::Sample(query.clone()))
        .await;
    let receipt = match replies.pop() {
        Some((_, Reply::Sample(r))) => r,
        Some((_, Reply::Denied)) => {
            report("denied")?;
            return Err(bad("sample not authorized"));
        }
        _ => return Err(bad("no authenticated sample reply")),
    };
    let s = Store::open(dir)?;
    let now = crate::now();
    p.live(now)?;
    bound(p, to, now)?;
    bound(p, &s.local.id, now)?;
    if s.participant()? != p
        || receipt.query.head != query.head
        || receipt.query.request_id != query.request_id
        || receipt.source != ctx.local.id
        || receipt.target != to
        || receipt.at_unix.abs_diff(now) > 10
    {
        return Err(bad("stale sample reply"));
    }
    verify(
        &p.device(to)?.public,
        "synthetic-sample",
        &(&query, &ctx.local.id, to, receipt.at_unix),
        &receipt.signature,
    )?;
    let result = record(dir, "sent", &receipt)?;
    report("confirmed")?;
    Ok(result)
}
