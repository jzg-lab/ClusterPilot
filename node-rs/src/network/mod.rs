//! Opt-in distributed network membership. No business actions, web login
//! state, EasyTier administrator keys or remote shell operations here.
mod decision;
pub(crate) mod endpoint;
mod forwards;
pub mod interface;
mod observe;
mod pair;
mod plan;
pub(crate) mod retirement;
mod sample;
mod store;
mod wire;

use crate::state_io::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use decision::*;
use plan::*;
use ring::rand::SecureRandom;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    fs::File,
    io::{Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};
use store::*;
use wire::{Context, Reply, Request};
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};

fn message(domain: &str, data: &impl Serialize) -> Result<Vec<u8>> {
    let mut raw = format!("clusterpilot network v1\0{domain}\0").into_bytes();
    serde_json::to_writer(&mut raw, data)?;
    Ok(raw)
}
fn digest(domain: &str, data: &impl Serialize) -> Result<String> {
    Ok(STANDARD.encode(ring::digest::digest(
        &ring::digest::SHA256,
        &message(domain, data)?,
    )))
}
fn verify(public: &str, domain: &str, data: &impl Serialize, sig: &str) -> Result<()> {
    let bytes = STANDARD
        .decode(sig)
        .map_err(|_| bad("malformed network signature"))?;
    UnparsedPublicKey::new(&ED25519, key(public)?)
        .verify(&message(domain, data)?, &bytes)
        .map_err(|_| bad("invalid network signature"))
}

fn validate(s: &Store, p: &Plan, expected: Option<&str>) -> Result<String> {
    p.check(&s.trust.network, &s.trust.root)?;
    s.history.check(s.current(), p)?;
    p.live(crate::now())?;
    let hash = p.digest()?;
    if expected.is_some_and(|h| h != hash) {
        return Err(bad("candidate differs from reviewed digest"));
    }
    Ok(hash)
}

// Change a single dimension without asking an operator to manually edit the
// full directory. Drafts are unsigned. They cannot mutate any local role.
fn draft(s: &Store, action: &str, values: &[String]) -> Result<Value> {
    let old = s.participant()?;
    let mut plan = old.clone();
    plan.version += 1;
    plan.previous = old.digest()?;
    plan.issued_unix = crate::now();
    match (action, values) {
        ("managers", ids) => plan.managers = ids.to_vec(),
        ("publishers", ids) => plan.publishers = ids.to_vec(),
        ("add", [path]) => plan.devices.push(decode(Path::new(path))?),
        ("retire", [id]) => {
            old.device(id)?;
            plan.devices.retain(|d| d.id != *id);
        }
        ("move", [id, ip, endpoint]) => {
            let d = plan
                .devices
                .iter_mut()
                .find(|d| d.id == *id)
                .ok_or_else(|| bad("unknown device"))?;
            d.ipv4 = ip.parse().map_err(|_| bad("invalid private address"))?;
            d.sync = endpoint.parse().map_err(|_| bad("invalid sync address"))?;
        }
        ("contacts", [path]) => plan.contacts = decode(Path::new(path))?,
        ("renew", [unix]) => {
            plan.expires_unix = unix
                .parse()
                .map_err(|_| bad("expected expiry in seconds"))?
        }
        _ => {
            return Err(bad(
                "expected managers, publishers, add, retire, move, contacts or renew",
            ));
        }
    }
    validate(s, &plan, None)?;
    Ok(json!(plan))
}

fn install(s: &mut Store, path: &Path, expected: &str) -> Result<Value> {
    install_history(s, decode(path)?, expected)
}

fn install_history(s: &mut Store, input: Vec<Decision>, expected: &str) -> Result<Value> {
    let target = input.last().ok_or_else(|| bad("empty history"))?.plan();
    if target.digest()? != expected
        || input.len() < s.chain.len()
        || (s.chain.is_empty() && s.trust.node.is_some() && !s.local.registered(target))
    {
        return Err(bad("wrong enrollment, stale history or unconfirmed head"));
    }
    let mut history = History::default();
    let mut prev = None;
    for (i, d) in input.iter().enumerate() {
        d.check(prev, &s.trust, &history)?;
        if s.chain
            .get(i)
            .is_some_and(|current| current.plan() != d.plan())
            || d.plan().issued_unix > crate::now()
        {
            return Err(bad("conflicting history or future decision"));
        }
        history.remember(d.plan());
        prev = Some(d.plan());
    }
    s.install_verified(input)?;
    s.status()
}

fn names(p: &Plan, current: &str) -> Vec<String> {
    p.devices
        .iter()
        .filter(|d| d.id != current)
        .map(|d| d.id.clone())
        .collect()
}

async fn commit_and_broadcast(ctx: &Context, decision: Decision) -> Result<(Value, bool)> {
    let retiring = ctx.prepare_retirements(&decision).await?;
    // Keep only an existing userspace path available for the final exchange.
    // Do not block the decision lock, the native filter or unrelated replies.
    let draining = retiring.drain(&ctx.dir);
    let mut peers = names(&ctx.plan, &ctx.local.id);
    peers.retain(|who| !retiring.contains(who));
    let already_stored = {
        let mut s = Store::open(&ctx.dir)?;
        let duplicate = s.plan()? == decision.plan();
        s.commit(decision.clone())?;
        duplicate
    };
    let request = Request::Push(Box::new(decision));
    let ((mut delivery, proofs), replies) = tokio::join!(
        async {
            let result = retiring.deliver(&ctx.local.id, &request).await;
            drop(draining);
            result
        },
        ctx.exchange(peers, request.clone())
    );
    let mut s = Store::open(&ctx.dir)?;
    for (who, incarnation, proof) in proofs {
        if retirement::record(&s, &who, incarnation, &proof).is_ok()
            && let Some(result) = delivery.get_mut(&who)
        {
            result["state"] = json!("acknowledged");
        }
    }
    for (who, r) in replies {
        if let Reply::Stored(receipt) = r
            && receipt.who == who
            && receipt.at_unix <= crate::now() + 5
            && receipt.verify(s.plan()?).is_ok()
        {
            s.note(receipt)?;
        }
    }
    let mut status = s.status()?;
    if !delivery.is_empty() {
        status["retirement_delivery"] = json!(delivery.into_values().collect::<Vec<_>>());
    }
    Ok((status, already_stored))
}

enum Proposal {
    Reviewed(Box<Plan>, String, Option<String>),
    AutoRenew(Head),
    Recover,
}

fn renewal_plan(s: &Store, expected: &Head, now: i64) -> Result<Plan> {
    let old = s.participant()?;
    old.live(now)?;
    if &s.state.head != expected || !old.manager(&s.local.id) || old.expires_unix - now > 48 * 3600
    {
        return Err(bad(
            "automatic renewal requires the current live manager decision within 48h",
        ));
    }
    let mut plan = old.clone();
    plan.version += 1;
    plan.previous = expected.digest.clone();
    plan.issued_unix = now;
    plan.expires_unix = now + crate::policy::WEEK;
    Ok(plan)
}

// Even when a quorum reports a previously accepted value, a background
// renewal cannot finish an unrelated change. An operator can recover it.
fn only_renews(old: &Plan, next: &Plan) -> bool {
    let mut expected = old.clone();
    expected.version += 1;
    expected.previous = next.previous.clone(); // verified by Approval::check
    expected.issued_unix = next.issued_unix;
    expected.expires_unix = next.expires_unix;
    next == &expected && next.expires_unix > old.expires_unix
}

// The operator on one manager approves once. Another manager may finish the
// in-flight decision but cannot replace it by silently rebasing the proposal.
async fn propose(dir: &Path, proposal: Proposal) -> Result<Value> {
    let automatic = matches!(proposal, Proposal::AutoRenew(_));
    let (ctx, requested, mut counter) = {
        let s = Store::open(dir)?;
        let ctx = Context::new(&s)?;
        if !ctx.plan.manager(&ctx.local.id) {
            return Err(bad("manager required"));
        }
        let candidate = match proposal {
            Proposal::Reviewed(plan, expected, owner) => Some((*plan, expected, owner)),
            Proposal::AutoRenew(head) => {
                let plan = renewal_plan(&s, &head, crate::now())?;
                let expected = plan.digest()?;
                Some((plan, expected, None))
            }
            Proposal::Recover => None,
        };
        let requested = match candidate {
            Some((plan, expected, owner)) => {
                if ctx.plan == plan && ctx.plan.digest()? == expected {
                    let mut status = s.status()?;
                    status["outcome"] = json!("already_committed");
                    return Ok(status);
                }
                let hash = validate(&s, &plan, Some(&expected))?;
                let approval = Approval {
                    plan,
                    by: ctx.local.id.clone(),
                    signature: ctx.local.sign("approval", &hash)?,
                    owner,
                };
                approval.check(&ctx.plan, &s.trust, &s.history)?;
                Some(approval)
            }
            None => None,
        };
        (ctx, requested, s.state.slot.promised.counter)
    };
    let old = &ctx.plan;
    // Reserve the ballot under the same lock as locally initiated votes,
    // so concurrent CLI invocations cannot use the same proposer/round.
    for _ in 0..3 {
        let prepare = {
            let mut s = Store::open(dir)?;
            if s.participant()? != old {
                return Err(bad("head changed, review before retrying"));
            }
            counter = counter
                .max(s.state.slot.promised.counter)
                .checked_add(1)
                .ok_or_else(|| bad("ballot exhausted"))?;
            let ballot = Ballot {
                counter,
                proposer: ctx.local.id.clone(),
            };
            s.state.slot.promised = ballot.clone();
            s.flush()?;
            Prepare {
                parent: old.digest()?,
                ballot,
            }
        };
        let mut promises = Vec::new();
        let mut prior = HashMap::new();
        let mut busy = false;
        for (id, r) in ctx
            .exchange(old.managers.clone(), Request::Prepare(prepare.clone()))
            .await
        {
            match r {
                Reply::Promised(p, accepted) if p.who == id => {
                    if let Some(a) = accepted {
                        prior.insert(a.digest()?, *a);
                    }
                    promises.push(p);
                }
                Reply::Busy(b) => {
                    counter = counter.max(b.counter);
                    busy = true;
                }
                _ => {}
            }
        }
        if promises.len() <= old.managers.len() / 2 && busy {
            continue;
        }
        let approval = match prepare.required(old, &promises)? {
            Some(hash) => prior
                .remove(&hash)
                .ok_or_else(|| bad("missing accepted proposal"))?,
            None => requested
                .clone()
                .ok_or_else(|| bad("no recoverable approval in quorum"))?,
        };
        let next = &approval.plan;
        {
            let s = Store::open(dir)?;
            if s.plan()? != old {
                return Err(bad("concurrent change, check latest status"));
            }
            approval.check(old, &s.trust, &s.history)?;
            if automatic {
                old.live(crate::now())?;
                if !only_renews(old, next) {
                    let mut status = s.status()?;
                    status["outcome"] = json!("manual_recovery_required");
                    return Ok(status);
                }
            }
        }
        let accept = Accept {
            prepare: prepare.clone(),
            promises,
            approval: approval.clone(),
        };
        let voters: BTreeSet<_> = old.managers.iter().chain(&next.managers).cloned().collect();
        if old.managers != next.managers {
            // Do not start phase 2 with an unreachable incoming majority.
            let ready = ctx.exchange(next.managers.clone(), Request::Status).await;
            let online = ready.iter().filter(|(who,r)| {
                matches!(r, Reply::Stored(ack) if ack.who == *who && ack.verify(old).is_ok())
            }).count();
            if online <= next.managers.len() / 2 {
                return Err(bad("incoming manager majority not ready"));
            }
        }
        let votes = ctx
            .exchange(
                voters.into_iter().collect(),
                Request::Accept(Box::new(accept)),
            )
            .await
            .into_iter()
            .filter_map(|(id, r)| match r {
                Reply::Voted(v) if v.who == id => Some(v),
                _ => None,
            })
            .collect();
        if automatic {
            old.live(crate::now())?;
        }
        let outcome = if requested
            .as_ref()
            .is_some_and(|wanted| wanted.plan == *next && wanted.by == approval.by)
        {
            "committed"
        } else {
            "recovered_previous"
        };
        let decided = Head::of(next)?;
        let approved_by = approval.by.clone();
        let certificate = Decision {
            approval,
            ballot: prepare.ballot,
            votes,
        };
        let (mut status, already_stored) = commit_and_broadcast(&ctx, certificate).await?;
        status["outcome"] = if already_stored {
            json!("already_committed")
        } else {
            json!(outcome)
        };
        status["approved_by"] = json!(approved_by);
        status["decided"] = json!(decided);
        return Ok(status);
    }
    Err(bad("concurrent ballot, inspect latest head and retry"))
}

// Members pull from all known managers and one rotating peer. A complete
// partition keeps the last verified version. No peer can install a version
// without the certificate chain, including during a change of managers.
async fn sync(dir: &Path) -> Result<Value> {
    for _ in 0..16 {
        let (ctx, receipt) = {
            let s = Store::open(dir)?;
            (Context::new(&s)?, s.receipt()?)
        };
        let mut peers: BTreeSet<String> = ctx.plan.managers.iter().cloned().collect();
        let others = names(&ctx.plan, &ctx.local.id);
        if !others.is_empty() {
            let pos = (crate::now() as usize / 3) % others.len();
            peers.insert(others[pos].clone());
        }
        peers.remove(&ctx.local.id);
        let replies = ctx
            .exchange(peers.into_iter().collect(), Request::Sync(receipt))
            .await;
        let mut forward = Vec::new();
        let mut update = None;
        {
            let mut s = Store::open(dir)?;
            if s.plan()? != &ctx.plan {
                continue;
            }
            for (id, r) in replies {
                match r {
                    Reply::Stored(ack)
                        if ack.who == id
                            && ack.at_unix <= crate::now() + 5
                            && ack.verify(&ctx.plan).is_ok() =>
                    {
                        s.note(ack)?
                    }
                    Reply::Update(item) if s.verify_next(&item).is_ok() => {
                        if update
                            .as_ref()
                            .is_some_and(|d: &Decision| d.plan() != item.plan())
                        {
                            return Err(bad("conflicting certificates, halt synchronization"));
                        }
                        update = Some(*item);
                    }
                    Reply::Ahead(head) if head.version > 0 && head.version < ctx.plan.version => {
                        let n = head.version as usize;
                        if s.chain[n - 1].plan().digest()? == head.digest {
                            forward.push((id, s.chain[n].clone()));
                        }
                    }
                    _ => {}
                }
            }
            if let Some(item) = update {
                s.commit(item)?;
                if !s.local.registered(s.plan()?) {
                    return s.status();
                }
                continue;
            }
        }
        for (id, item) in forward {
            ctx.exchange(vec![id], Request::Push(Box::new(item))).await;
        }
        break;
    }
    Store::open(dir)?.status()
}

async fn sync_via(dir: &Path, to: &str, port: u16) -> Result<Value> {
    for _ in 0..16 {
        let (ctx, ack) = {
            let s = Store::open(dir)?;
            (Context::new(&s)?, s.receipt()?)
        };
        let response = ctx.sync_via(to, port, ack).await?;
        let mut s = Store::open(dir)?;
        if s.participant()? != &ctx.plan {
            continue;
        }
        match response {
            Reply::Update(next) => s.commit(*next)?,
            Reply::Stored(r) if r.who == to => {
                s.note(r)?;
                return s.status();
            }
            _ => return Err(bad("peer could not confirm the current decision")),
        }
    }
    Err(bad("history not yet synchronized, check head and repeat"))
}

// A local copy of an earlier decision is insufficient. Require a live,
// mutually authenticated peer to confirm the same signed head. No update
// or service grant is exchanged by this read-only operation.
async fn confirm(dir: &Path, to: &str) -> Result<Value> {
    let ctx = Context::new(&Store::open(dir)?)?;
    ctx.plan.live(crate::now())?;
    if to == ctx.local.id {
        return Err(bad("another enrolled peer required"));
    }
    let results = ctx.exchange(vec![to.to_owned()], Request::Status).await;
    let Some((_, Reply::Stored(ack))) = results.first() else {
        return Err(bad("no authenticated peer confirmation"));
    };
    let s = Store::open(dir)?;
    let p = s.participant()?;
    p.live(crate::now())?;
    if p != &ctx.plan || ack.who != to || ack.at_unix.abs_diff(crate::now()) > 10 {
        return Err(bad("stale or changed confirmation"));
    }
    ack.verify(p)?;
    Ok(
        json!({"peer":to,"head":s.state.head,"incarnation":ack.incarnation,
        "confirmed_unix":ack.at_unix,"service_verified":false}),
    )
}

pub async fn network_command(args: &[String]) -> Result<Value> {
    if args.len() == 1 && args[0] == "member-keygen" {
        return member_credential(true);
    }
    if args.len() == 1 && args[0] == "member-public" {
        return member_credential(false);
    }
    let [cmd, dir, rest @ ..] = args else {
        return Err(bad("expected command and private network directory"));
    };
    let d = Path::new(dir);
    match (cmd.as_str(), rest) {
        ("members", []) => Ok(json!(interface::Snapshot::load(d)?)),
        ("members-since", [version, digest]) => interface::Snapshot::changes_since(
            d,
            version
                .parse()
                .map_err(|_| bad("expected membership version"))?,
            digest,
        ),
        ("path", [target]) => interface::path_observation(d, target).await,
        ("node-api", []) => Ok(json!({"schema":1})),
        ("snapshot", []) => {
            let s = Store::open(d)?;
            let p = s.participant()?;
            Ok(json!({"plan":p, "status":s.status()?, "ingress":p.ingress(&s.local,crate::now())?}))
        }
        ("owner", [network]) => store::create(d, network, None),
        ("enroll", [network, who, root]) => store::create(d, network, Some((who, root))),
        ("pair-request", [spec]) => pair::request(d, Path::new(spec)),
        ("pair-inspect", [file, mark]) => pair::inspect(d, Path::new(file), mark),
        ("pair-admit", [file, mark]) => pair::admit(d, Path::new(file), mark).await,
        ("pair-accept", [file, head, request]) => {
            pair::accept(d, Path::new(file), head, Path::new(request))
        }
        ("draft", [action, values @ ..]) => draft(&Store::open(d)?, action, values),
        ("request", [spec]) => {
            let request: Enrollment = decode(Path::new(spec))?;
            Ok(json!(request.request(&Store::open(d)?)?))
        }
        ("review", [input]) => {
            let s = Store::open(d)?;
            let plan: Plan = decode(Path::new(input))?;
            let hash = validate(&s, &plan, None)?;
            Ok(
                json!({"digest":hash,"plan":plan,"owner_required":s.current().is_none_or(|old|plan.protected_change(old))}),
            )
        }
        ("bootstrap", [input, expected]) | ("designate", [input, expected]) => {
            let mut s = Store::open(d)?;
            if s.trust.node.is_some() {
                return Err(bad("offline network owner required"));
            }
            let plan: Plan = decode(Path::new(input))?;
            let hash = validate(&s, &plan, Some(expected))?;
            if cmd == "bootstrap" && s.chain.is_empty() {
                let approval = Approval {
                    plan,
                    by: String::new(),
                    signature: s.local.sign("genesis", &hash)?,
                    owner: None,
                };
                s.commit(Decision {
                    approval,
                    ballot: Ballot::default(),
                    votes: Vec::new(),
                })?;
                s.status()
            } else if cmd == "designate" && plan.protected_change(s.plan()?) {
                Ok(json!(s.local.sign("designation", &hash)?))
            } else {
                Err(bad("unexpected owner operation"))
            }
        }
        ("export", []) => Ok(json!(Store::open(d)?.chain)),
        ("ingress", []) => {
            let s = Store::open(d)?;
            s.participant()?.ingress(&s.local, crate::now())
        }
        ("install", [input, expected]) => install(&mut Store::open(d)?, Path::new(input), expected),
        ("contacts", files) if files.len() <= 1 => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct MemberPublic {
                pubkey: String,
            }
            let s = Store::open(d)?;
            let public = files
                .first()
                .map(|file| decode::<MemberPublic>(Path::new(file)))
                .transpose()?;
            s.participant()?.contacts_for(
                &s.local,
                public.as_ref().map(|k| k.pubkey.as_str()),
                crate::now(),
            )
        }
        ("observer", [cli, port]) => observe::configure(d, cli, port),
        ("refresh-forwards", [instance, previous, expected]) => {
            forwards::refresh(d, instance, previous, expected)
        }
        ("probe", [to]) => observe::probe(d, to).await,
        ("discovery", []) => observe::discovery(d),
        ("check-publisher", []) => observe::check_local_publication(d),
        ("verify", [to]) => {
            let receipt = confirm(d, to).await?;
            let mut probe = observe::probe(d, to).await?;
            if probe["head"] != receipt["head"] {
                return Err(bad(
                    "membership changed between confirmation and path observation",
                ));
            }
            probe["state"] = json!("connected");
            probe["incarnation"] = receipt["incarnation"].clone();
            probe["confirmed_unix"] = receipt["confirmed_unix"].clone();
            Ok(probe)
        }
        ("publications", []) => observe::publications(d).await,
        ("retirement-receipt", []) => Ok(json!(retirement::issue(&Store::open(d)?)?)),
        ("confirm-retirement", [who, incarnation, file]) => retirement::record(
            &Store::open(d)?,
            who,
            incarnation
                .parse()
                .map_err(|_| bad("expected retired incarnation"))?,
            &decode(Path::new(file))?,
        ),
        ("retirement", [who, incarnation]) => observe::retirement(
            d,
            who,
            incarnation
                .parse()
                .map_err(|_| bad("expected retired incarnation"))?,
        ),
        ("status", []) => Store::open(d)?.status(),
        ("plan", []) => Ok(json!(Store::open(d)?.plan()?)),
        ("approve", [input, expected, owner @ ..]) if owner.len() <= 1 => {
            let signature = owner.first().map(|p| decode(Path::new(p))).transpose()?;
            propose(
                d,
                Proposal::Reviewed(decode(Path::new(input))?, expected.clone(), signature),
            )
            .await
        }
        ("auto-renew", [version, digest]) => {
            let expected = Head {
                version: version
                    .parse()
                    .map_err(|_| bad("expected parent version"))?,
                digest: digest.clone(),
            };
            propose(d, Proposal::AutoRenew(expected)).await
        }
        ("recover", []) => propose(d, Proposal::Recover).await,
        ("sync", []) => sync(d).await,
        ("confirm", [to]) => confirm(d, to).await,
        ("allow-sample", [from, seconds]) => sample::allow(d, from, seconds),
        ("sample", [to]) => sample::read_sample(d, to).await,
        ("sync-via", [to, port]) => {
            sync_via(
                d,
                to,
                port.parse().map_err(|_| bad("expected loopback port"))?,
            )
            .await
        }
        ("serve", [addr]) => {
            wire::serve(
                d,
                addr.parse()
                    .map_err(|_| bad("expected enrolled sync address"))?,
            )
            .await
        }
        ("render", []) | ("check", []) => {
            let s = Store::open(d)?;
            let n = s.project(cmd == "check")?;
            if !s.participant()?.publisher(&s.local.id) {
                return Err(bad("only a designated publisher can render"));
            }
            s.plan()?.live(crate::now())?;
            Ok(json!({"head":s.state.head,"active_members":n,"runtime_verified":false}))
        }
        _ => Err(bad(
            "expected owner, enroll, request, draft, review, bootstrap, designate, export, install, status, plan, approve, recover, sync, sync-via, serve, observer, confirm, probe, publications, retirement, contacts, ingress, render or check",
        )),
    }
}

// Compatibility helper for disposable, source-local X25519 identities used
// by the existing isolation harness. It stores only a private key in a
// mode-0700 working directory and emits only the public key.
fn member_credential(create: bool) -> Result<Value> {
    let directory = File::open(".")?;
    let permissions = directory.metadata()?.permissions().mode();
    if permissions & 0o077 != 0 {
        return Err(bad("private working directory required"));
    }
    const NAME: &str = "member.credential";
    let raw = if create {
        let mut private = [0_u8; 32];
        ring::rand::SystemRandom::new()
            .fill(&mut private)
            .map_err(|_| bad("randomness unavailable"))?;
        let encoded = STANDARD.encode(private);
        let fd = rustix::fs::openat(
            &directory,
            NAME,
            rustix::fs::OFlags::WRONLY
                .union(rustix::fs::OFlags::CREATE)
                .union(rustix::fs::OFlags::EXCL)
                .union(rustix::fs::OFlags::CLOEXEC)
                .union(rustix::fs::OFlags::NOFOLLOW),
            rustix::fs::Mode::from_raw_mode(0o600),
        )?;
        let mut file: File = fd.into();
        file.write_all(encoded.as_bytes())?;
        file.sync_all()?;
        directory.sync_all()?;
        private
    } else {
        let fd = rustix::fs::openat(
            &directory,
            NAME,
            rustix::fs::OFlags::RDONLY
                .union(rustix::fs::OFlags::CLOEXEC)
                .union(rustix::fs::OFlags::NONBLOCK)
                .union(rustix::fs::OFlags::NOFOLLOW),
            rustix::fs::Mode::empty(),
        )?;
        let file: File = fd.into();
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.mode() & 0o077 != 0 || metadata.size() != 44 {
            return Err(bad("invalid local member credential"));
        }
        let mut encoded = String::new();
        file.take(45).read_to_string(&mut encoded)?;
        let decoded = STANDARD
            .decode(&encoded)
            .map_err(|_| bad("invalid local member credential"))?;
        if encoded.len() != 44 || STANDARD.encode(&decoded) != encoded {
            return Err(bad("invalid local member credential"));
        }
        let bytes: [u8; 32] = decoded
            .try_into()
            .map_err(|_| bad("invalid local member credential"))?;
        bytes
    };
    let public = x25519(raw, X25519_BASEPOINT_BYTES);
    Ok(json!({"pubkey": STANDARD.encode(public)}))
}

#[cfg(test)]
mod tests;
