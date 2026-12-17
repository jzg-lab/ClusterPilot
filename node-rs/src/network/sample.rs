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
    if key(&q.request_id).is_err() {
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
    let head = Head::of(p)?;
    if q.head != head {
        if q.head.version.abs_diff(head.version) != 1
            || (q.head.version < head.version && q.head.digest != p.previous)
            || key(&q.head.digest).is_err()
        {
            return Err(bad("incompatible sample decision"));
        }
        return Ok(Reply::SampleNotExecuted {
            request_id: q.request_id,
            head,
        });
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

// Only an unchanged pair can finish a read across one certified transition.
// Check the original deadlines as well as today's. A renewal cannot revive
// an expired request, nor can a replacement inherit a pending read.
fn check_pair(before: &Plan, current: &Plan, source: &str, target: &str, now: i64) -> Result<()> {
    before.live(now)?;
    current.live(now)?;
    if before != current
        && (current.version != before.version + 1 || current.previous != before.digest()?)
    {
        return Err(bad("unrelated sample history"));
    }
    for who in [source, target] {
        bound(before, who, now)?;
        bound(current, who, now)?;
        if before.device(who)? != current.device(who)?
            || before.publisher(who) != current.publisher(who)
            || before.manager(who) != current.manager(who)
        {
            return Err(bad("sample participant changed"));
        }
    }
    Ok(())
}

// Accelerate the normal signed replication protocol for this pair. A
// version hint alone cannot install a decision. Only a one-step transition
// which preserves both identities, roles and lifetimes may resume a read.
async fn aligned(ctx: &Context, to: &str, remote: &Head) -> Result<Context> {
    let local = Head::of(&ctx.plan)?;
    if remote.version.abs_diff(local.version) != 1
        || (remote.version < local.version && remote.digest != ctx.plan.previous)
    {
        return Err(bad("unexpected sample version hint"));
    }
    let expected = if local.version > remote.version {
        &local
    } else {
        remote
    };
    let (fresh, request) = {
        let s = Store::open(&ctx.dir)?;
        let fresh = Context::new(&s)?;
        check_pair(&ctx.plan, &fresh.plan, &ctx.local.id, to, crate::now())?;
        let request = if remote.version < local.version {
            if s.state.head != local {
                return Err(bad("another transition during sample"));
            }
            let old = s
                .chain
                .get(s.chain.len().saturating_sub(2))
                .ok_or_else(|| bad("missing previous decision"))?
                .plan();
            check_pair(old, &fresh.plan, &ctx.local.id, to, crate::now())?;
            Request::Push(Box::new(
                s.chain.last().ok_or_else(|| bad("empty history"))?.clone(),
            ))
        } else if s.state.head == local {
            Request::Sync(s.receipt()?)
        } else if s.state.head == *expected {
            Request::Status
        } else {
            return Err(bad("different local sample decision"));
        };
        (fresh, request)
    };
    let mut replies = fresh.exchange(vec![to.to_owned()], request).await;
    let ack = match replies.pop() {
        Some((_, Reply::Stored(ack))) => ack,
        Some((_, Reply::Update(item)))
            if remote.version > local.version && Head::of(item.plan())? == *remote =>
        {
            let fresh = {
                let mut s = Store::open(&ctx.dir)?;
                check_pair(&ctx.plan, item.plan(), &ctx.local.id, to, crate::now())?;
                s.commit(*item)?;
                Context::new(&s)?
            };
            let mut replies = fresh.exchange(vec![to.to_owned()], Request::Status).await;
            let Some((_, Reply::Stored(ack))) = replies.pop() else {
                return Err(bad("sample peer did not confirm update"));
            };
            ack
        }
        _ => return Err(bad("sample decisions have not converged")),
    };
    let fresh = Context::new(&Store::open(&ctx.dir)?)?;
    check_pair(&ctx.plan, &fresh.plan, &ctx.local.id, to, crate::now())?;
    if ack.who != to || ack.stored != *expected || ack.at_unix.abs_diff(crate::now()) > 10 {
        return Err(bad("sample peer did not confirm decision"));
    }
    ack.verify(&fresh.plan)?;
    Ok(fresh)
}

pub(super) async fn read_sample(dir: &Path, to: &str) -> Result<Value> {
    let mut ctx = Context::new(&Store::open(dir)?)?;
    let original = ctx.plan.clone();
    let now = crate::now();
    check_pair(&ctx.plan, &ctx.plan, &ctx.local.id, to, now)?;
    if to == ctx.local.id {
        return Err(bad("expected another device"));
    }
    let mut random = [0u8; 32];
    SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| bad("randomness unavailable"))?;
    let mut query = Query {
        head: Head::of(&ctx.plan)?,
        request_id: STANDARD.encode(random),
    };
    // Persist the attempt before sending. A lost reply must never turn a
    // previous success into evidence for this request.
    let attempt = dir.join("last-sample-attempt.json");
    let report = |query: &Query, outcome: &str, realigned: bool, parallel_setup: bool| {
        write_json(
            &attempt,
            &json!({"request_id":query.request_id,"head":query.head,"target":to,
                    "started_unix":now,"outcome":outcome,"synthetic_only":true,
                    "realigned":realigned,"parallel_setup":parallel_setup}),
        )
    };
    let mut realigned = false;
    let mut parallel_setup = false;
    let receipt = loop {
        report(&query, "unconfirmed", realigned, parallel_setup)?;
        let (reply, parallel) = ctx
            .send_sample(to, query.clone())
            .await
            .map_err(|_| bad("no authenticated sample reply"))?;
        parallel_setup |= parallel;
        match reply {
            Reply::Sample(r) => break r,
            Reply::Denied => {
                report(&query, "denied", realigned, parallel_setup)?;
                return Err(bad("sample not authorized"));
            }
            Reply::SampleNotExecuted { request_id, head } if request_id == query.request_id => {
                report(&query, "not_executed", realigned, parallel_setup)?;
                if realigned {
                    return Err(bad("sample decision changed again"));
                }
                ctx = tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    aligned(&ctx, to, &head),
                )
                .await
                .map_err(|_| bad("sample decision confirmation timed out"))??;
                query.head = Head::of(&ctx.plan)?;
                realigned = true;
            }
            _ => return Err(bad("no authenticated sample reply")),
        }
    };
    let s = Store::open(dir)?;
    let now = crate::now();
    check_pair(&original, s.participant()?, &ctx.local.id, to, now)?;
    if receipt.query.head != query.head
        || receipt.query.request_id != query.request_id
        || receipt.source != ctx.local.id
        || receipt.target != to
        || receipt.at_unix.abs_diff(now) > 10
    {
        return Err(bad("stale sample reply"));
    }
    verify(
        &ctx.plan.device(to)?.public,
        "synthetic-sample",
        &(&query, &ctx.local.id, to, receipt.at_unix),
        &receipt.signature,
    )?;
    let result = record(dir, "sent", &receipt)?;
    report(&query, "confirmed", realigned, parallel_setup)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::tests::Fixture;

    fn request(plan: &Plan) -> Query {
        Query {
            head: Head::of(plan).unwrap(),
            request_id: STANDARD.encode([7; 32]),
        }
    }

    #[test]
    fn a_different_members_exit_does_not_look_like_a_lost_reply() {
        let mut lab = Fixture::with_publishers(&["host4", "host5"]);
        let mut next = lab.next();
        next.devices.pop();
        let removal = lab.signed(next.clone(), &[0, 1]);
        let target = lab.peers.remove(4);
        let dir = target.path.clone();
        drop(target);
        allow(&dir, "host4", "60").unwrap();
        let mut target = Store::open(&dir).unwrap();
        let old = target.plan().unwrap().clone();
        let received = dir.join("last-sample-received.json");
        // First the sender learns the retirement. Then swap their roles.
        let ahead = answer(&target, "host4", request(&next));
        assert!(
            ahead.is_ok(),
            "receiver dropped a request during signed rollout"
        );
        assert!(!received.exists());
        target.commit(removal).unwrap();
        let behind = answer(&target, "host4", request(&old));
        assert!(
            behind.is_ok(),
            "sender lag mistaken for a transport failure"
        );
        assert!(!received.exists());
        assert!(matches!(
            answer(&target, "host4", request(&next)),
            Ok(Reply::Sample(_))
        ));
        assert!(received.exists());
    }
}
