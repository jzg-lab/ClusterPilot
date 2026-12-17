//! Deterministic synthetic fixtures, never linked into a product executable.
use clusterpilot_node::{access::Principal, answers::*};
use serde_json::{Value, json};
use std::path::Path;
const NOW: i64 = 1797379200;
const WHO: Principal<'static> = Principal {
    source: "Mac",
    agent: "builder",
};
fn sample<T>(id: &str, value: T) -> Sample<T> {
    Sample {
        request_id: id.repeat(32),
        at: "2026-12-15T23:59:58Z".into(),
        sampled_at: "2026-12-15T23:59:57Z".into(),
        value,
    }
}
fn node(name: &str, rev: &str) -> Evidence {
    Evidence {
        node: name.into(),
        generation: 3,
        project: "website".into(),
        service: true,
        reachable: Some(true),
        capacity: Some(sample(
            if name == "Tokyo" { "1" } else { "2" },
            Capacity {
                os: "linux".into(),
                arch: "x86_64".into(),
                cpu_threads: 8,
                memory_available_bytes: 6 << 30,
                memory_total_bytes: 8 << 30,
                disk_total_bytes: 64 << 30,
                disk_available_bytes: 16 << 30,
            },
        )),
        revision: Some(sample(
            if name == "Tokyo" { "3" } else { "4" },
            Revision {
                branch: Some("main".into()),
                commit: rev.repeat(40),
            },
        )),
    }
}
fn fixtures() -> Vec<(&'static str, Vec<Answer>)> {
    let grant = |name: &str| Grant {
        node: name.into(),
        generation: 3,
        project: "website".into(),
        capacity: true,
        preview: name == "Tokyo",
        inspect_job: name == "Tokyo",
    };
    let s = Scope {
        source: "Mac".into(),
        agent: "builder".into(),
        version: 11,
        floor: 11,
        issued: NOW - 60,
        until: NOW + 180,
        grants: vec![grant("Tokyo"), grant("Studio")],
        inspect_host: true,
    };
    let q = Query {
        project: "website".into(),
        input: "a".repeat(40),
        requirements: "cpu_threads=4&memory_mib=2048&disk_mib=512".into(),
        version: 21,
        complete: true,
    };
    let data = [node("Tokyo", "a"), node("Studio", "b")];
    let base = project(WHO, &s, &q, &data, None, NOW).unwrap();
    let r = &base
        .copies
        .iter()
        .find(|d| d.node == "Tokyo")
        .unwrap()
        .reference;
    assert_eq!(base.counts.get(&Preview::Ready), Some(&1));
    assert_eq!(base.counts.get(&Preview::Denied), Some(&1));
    assert_eq!(base.versions.len(), 2);
    recheck(WHO, &s, &q, &data[0], &base, r, NOW).unwrap();
    for t in [NOW - 1, NOW + 30] {
        assert!(recheck(WHO, &s, &q, &data[0], &base, r, t).is_err())
    }
    let replacement = Evidence {
        generation: 4,
        ..data[0].clone()
    };
    assert!(recheck(WHO, &s, &q, &replacement, &base, r, NOW).is_err());
    let mut changed = data.clone();
    changed[0] = node("Tokyo", "c");
    let conflict = project(WHO, &s, &q, &changed, None, NOW).unwrap();
    assert!(recheck(WHO, &s, &q, &changed[0], &base, r, NOW).is_err());
    assert_eq!(conflict.counts.get(&Preview::Conflict), Some(&1));
    let mut unavailable = data.clone();
    unavailable[0].reachable = Some(false);
    unavailable[0].capacity.as_mut().unwrap().sampled_at = "2026-12-15T23:57:00Z".into();
    unavailable[1].revision = None;
    let offline = project(WHO, &s, &q, &unavailable, None, NOW).unwrap();
    unavailable[0].reachable = Some(true);
    let expired = project(WHO, &s, &q, &unavailable, None, NOW).unwrap();
    assert_eq!(expired.counts.get(&Preview::Expired), Some(&1));
    let mut dep = Departure {
        version: 13,
        observed: NOW - 2,
        relay: Relay::Required,
        complete: true,
        job: Some(Job {
            id: "7".repeat(32),
            node: "Tokyo".into(),
            generation: 3,
            project: "website".into(),
            revision: q.input.clone(),
            accepted: Some(true),
            complete_input: true,
            needs_source: false,
            result_elsewhere: true,
            lookup_elsewhere: true,
        }),
    };
    let review = |d: &Departure| project(WHO, &s, &q, &data, Some(d), NOW).unwrap();
    let only = review(&dep);
    assert_eq!(only, review(&dep));
    assert_eq!(only.impact.as_ref().unwrap().host, Host::OnlyRelay);
    let mut revision_only = s.clone();
    revision_only.inspect_host = false;
    revision_only.grants[0].inspect_job = false;
    let mut private = dep.clone();
    private.observed = i64::MIN;
    private.job.as_mut().unwrap().id.clear();
    assert_eq!(
        project(WHO, &revision_only, &q, &data, Some(&private), NOW).unwrap(),
        project(WHO, &revision_only, &q, &data, None, NOW).unwrap()
    );
    assert!(project(WHO, &s, &q, &data, Some(&private), NOW).is_err());
    revision_only.inspect_host = true;
    let host_only = project(WHO, &revision_only, &q, &data, Some(&dep), NOW).unwrap();
    let review_only = host_only.impact.unwrap();
    assert_eq!(review_only.host, Host::OnlyRelay);
    assert!(review_only.task_id.is_none());
    assert_eq!(review_only.task, Task::Unverified);
    dep.relay = Relay::VerifiedAlternative;
    let alternate = review(&dep);
    assert_eq!(alternate.impact.as_ref().unwrap().host, Host::WithinScope);
    dep.complete = false;
    let partial = review(&dep);
    assert_eq!(partial.impact.as_ref().unwrap().host, Host::Unknown);
    dep.complete = true;
    dep.job.as_mut().unwrap().complete_input = false;
    let pending = review(&dep);
    assert_eq!(pending.impact.as_ref().unwrap().task, Task::NeedsSource);
    dep.job.as_mut().unwrap().accepted = None;
    let uncertain = review(&dep);
    assert_eq!(
        uncertain.impact.as_ref().unwrap().task,
        Task::CheckOriginalId
    );
    let narrower = Scope {
        grants: vec![grant("Studio")],
        version: 12,
        inspect_host: false,
        ..s.clone()
    };
    assert!(recheck(WHO, &narrower, &q, &data[0], &base, r, NOW).is_err());
    let after = project(WHO, &narrower, &q, &data, Some(&dep), NOW).unwrap();
    assert!(after.impact.is_none());
    assert!(after.lookup(r).is_none() && after.search("Tokyo").is_empty());
    let mut hidden_changed = data.clone();
    hidden_changed[0]
        .revision
        .as_mut()
        .unwrap()
        .value
        .commit
        .clear();
    assert_eq!(
        after,
        project(WHO, &narrower, &q, &hidden_changed, Some(&dep), NOW).unwrap()
    );
    let observer = Principal {
        source: "Mac",
        agent: "observer",
    };
    assert!(project(observer, &s, &q, &data, None, NOW).is_err());
    let other = Scope {
        agent: "observer".into(),
        ..narrower.clone()
    };
    let limited = project(observer, &other, &q, &data, None, NOW).unwrap();
    let empty = project(
        WHO,
        &Scope {
            grants: vec![],
            version: 13,
            ..narrower
        },
        &q,
        &data,
        None,
        NOW,
    )
    .unwrap();
    for stale in [
        Scope {
            floor: 12,
            ..s.clone()
        },
        Scope {
            issued: NOW + 1,
            ..s.clone()
        },
        Scope {
            until: NOW,
            ..s.clone()
        },
    ] {
        assert!(project(WHO, &stale, &q, &data, None, NOW).is_err())
    }
    vec![
        ("normal", vec![base.clone()]),
        ("conflict", vec![conflict]),
        ("unavailable", vec![offline, expired]),
        (
            "departure",
            vec![only, alternate, partial, pending, uncertain],
        ),
        ("narrowed", vec![base, after, limited, empty]),
    ]
}
fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/answers");
    for (name, answers) in fixtures() {
        let path = dir.join(format!("{name}.json"));
        if std::env::args().nth(1).as_deref() == Some("--write") {
            std::fs::write(
                &path,
                format!("{}\n", serde_json::to_string_pretty(&answers).unwrap()),
            )
            .unwrap();
        }
        let saved = std::fs::read(&path).unwrap();
        let actual: Vec<Value> = serde_json::from_slice(&saved).unwrap();
        assert_eq!(actual.len(), answers.len());
        for (value, expected) in actual.iter().zip(&answers) {
            verify(&serde_json::to_vec(value).unwrap(), expected).unwrap();
            let mut bad = value.clone();
            bad["extra"] = json!(true);
            assert!(verify(&serde_json::to_vec(&bad).unwrap(), expected).is_err());
        }
        println!("{}", json!({"case":name,"answers":answers}));
    }
}
