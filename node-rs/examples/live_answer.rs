//! Contract test for the existing authenticated read endpoints. No listener,
//! secrets, or production fallback. Only accepts paired disposable test replies.
use clusterpilot_node::{access::Principal, answers::*};
use serde::Deserialize;
use std::io;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    request_id: String,
    sampled_at: String,
    // Added from the source audit, after checking the remote request ID.
    at: String,
    node: String,
    resources: Option<Capacity>,
    project: Option<String>,
    revision: Option<Revision>,
}
impl Receipt {
    fn sample<T>(self, value: T) -> Sample<T> {
        Sample {
            request_id: self.request_id,
            sampled_at: self.sampled_at,
            at: self.at,
            value,
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    resources: Receipt,
    revision: Receipt,
}
fn main() {
    let Pair {
        mut resources,
        mut revision,
    } = serde_json::from_reader(io::stdin()).unwrap();
    assert_eq!(resources.node, "Studio");
    assert_eq!(revision.node, resources.node);
    assert_ne!(resources.request_id, revision.request_id);
    assert!(
        resources.project.is_none() && resources.revision.is_none() && revision.resources.is_none()
    );
    assert_eq!(revision.project.as_deref(), Some("website"));
    let capacity = resources.resources.take().unwrap();
    let tip = revision.revision.take().unwrap();
    let who = Principal {
        source: "Mac",
        agent: "builder",
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let query = Query {
        project: "website".into(),
        input: tip.commit.clone(),
        requirements: "cpu_threads=1".into(),
        version: 1,
        complete: false,
    };
    // The fixture has a single generation for its lifetime. No production
    // generation, preview, relay status or task acceptance is inferred.
    let scope = Scope {
        source: who.source.into(),
        agent: who.agent.into(),
        issued: now - 1,
        until: now + 30,
        version: 1,
        floor: 1,
        inspect_host: false,
        grants: vec![Grant {
            node: resources.node.clone(),
            generation: 1,
            project: query.project.clone(),
            capacity: true,
            preview: false,
            inspect_job: false,
        }],
    };
    let data = [Evidence {
        node: resources.node.clone(),
        generation: 1,
        project: query.project.clone(),
        service: false,
        reachable: None,
        capacity: Some(resources.sample(capacity)),
        revision: Some(revision.sample(tip)),
    }];
    let answer = project(who, &scope, &query, &data, None, now).unwrap();
    let row = &answer.copies[0];
    assert_eq!(row.capacity_state, Freshness::Current);
    assert_eq!(row.revision_state, Freshness::Current);
    assert_eq!(row.preview, Preview::Unsupported);
    assert!(recheck(who, &scope, &query, &data[0], &answer, &row.reference, now).is_err());
    let other = Principal {
        source: "Mac",
        agent: "other",
    };
    assert!(project(other, &scope, &query, &data, None, now).is_err());
    let bytes = serde_json::to_vec(&answer).unwrap();
    verify(&bytes, &answer).unwrap();
    println!("{}", String::from_utf8(bytes).unwrap());
}
