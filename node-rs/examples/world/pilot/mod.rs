//! Local resource pilot. Owner terminal → scoped MCP server or loopback page
//! → independently checked target. Never attaches a production node.
use super::*;
use clusterpilot_node::support::{nonce, token};
use serde::{Deserialize, Serialize};
use std::fs;
mod assistant;
mod catalog;
mod curator;
mod guidance;
mod mcp;
pub(super) mod page;
mod session;
mod target;
use catalog::{Change, *};
use session::*;

const HELP: &str = "cognition_world pilot
  init DIR MANIFEST.json
  local DIR ABSOLUTE_CHECKOUT
  grant DIR NAME view|release|copy-ID|maintain|builder|learn|recall|recall+release|recall+copy-ID SECONDS NEW_KEY_FILE
  revoke DIR NAME
  mcp DIR KEY_FILE
  bridge DIR ALLOWED_SCOPE... (private web gateway pipe)
  serve DIR [PORT [LOCAL_MODEL_PORT MODEL]]
  list DIR | log DIR TASK | review DIR TASK | receipt DIR REQUEST
  checks DIR owner|builder
  drain DIR
  explain DIR TASK LOCAL_PORT MODEL [CONCEPT_ID]
  add DIR CHECKOUT.json | switch DIR ID | turnover DIR ID
  builder DIR yes|no|unknown
Only use a new workspace and explicitly registered local checkouts. Grant names are single-use.";
fn code(e: &Fault) -> &'static str {
    match e {
        Fault::Denied => "denied",
        Fault::Stale => "stale",
        Fault::Invalid(s) => s,
        Fault::Conflict => "conflict",
        Fault::Confirmation => "confirmation_required",
        Fault::Storage(_) => "storage_unavailable",
        Fault::Encoding(_) => "invalid_request",
    }
}
fn input<T: serde::de::DeserializeOwned>(path: &str) -> Result<T, Box<dyn std::error::Error>> {
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > 65536 {
        return Err("manifest size".into());
    }
    Ok(serde_json::from_reader(file.take(65536))?)
}

pub async fn command(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let [cmd, folder, rest @ ..] = args else {
        println!("{HELP}");
        return Ok(());
    };
    let dir = Path::new(folder);
    if let ("init", [path]) = (cmd.as_str(), rest) {
        catalog::init(dir, input(path)?)?;
        println!("{}", json!({"created":true,"catalog":catalog(&db(dir)?)?}));
        return Ok(());
    }
    if let ("local", [path]) = (cmd.as_str(), rest) {
        catalog::local(dir, Path::new(path))?;
        println!("{}", json!({"catalog":catalog(&db(dir)?)?}));
        return Ok(());
    }
    if fs::read_to_string(dir.join("pilot.kind"))? != "resource-pilot-v1\n" {
        return Err("not a pilot workspace".into());
    }
    if cmd == "target" && rest.is_empty() {
        println!("{}", target::receive(dir));
        return Ok(());
    }
    let mut k = open_workspace(folder)?;
    if matches!(cmd.as_str(), "serve" | "mcp" | "bridge") && drain(&mut k, dir).is_err() {
        eprintln!("A past review is pending. Recheck with pilot drain.");
    }
    let value = match (cmd.as_str(), rest) {
        ("grant", [name, scope, ttl, file]) => {
            if name.starts_with("local-") {
                return Err("local- is reserved for the page assistant".into());
            }
            json!(issue_file(
                dir,
                &mut k,
                name,
                Scope::parse(scope)?,
                ttl.parse()?,
                Path::new(file),
                None
            )?)
        }
        ("revoke", [name]) => {
            revoke(dir, &mut k, &format!("agent-{name}"))?;
            json!({"revoked":true})
        }
        ("bridge", scopes) => return mcp::bridge::run(&mut k, dir, scopes),
        ("mcp", [file]) => return mcp::run(&mut k, dir, token(Path::new(file))?),
        ("list", []) => {
            json!({"catalog":catalog(&db(dir)?)?,"tasks":k.recent_tasks(&ctx("reviewer","index",now()),50)?})
        }
        ("log", [task]) => page::detail(&k, dir, task)?,
        ("checks", [topic]) => {
            let link = match topic.as_str() {
                "owner" => MAINTAINER,
                "builder" => BUILDER,
                _ => return Err(HELP.into()),
            };
            let checks = k.recent_relation_checks(&ctx("reviewer", "index", now()), link, 8)?;
            let history: Vec<_> = checks
                .into_iter()
                .map(|(task, r)| json!({"task":task, "request":r.request, "observed":r.observed}))
                .collect();
            json!({"topic":topic,"history":history})
        }
        ("drain", []) => json!({"recovered":drain(&mut k,dir)?}),
        ("review", [task]) => json!(review(&mut k, dir, task)?),
        ("explain", [task, port, model]) => {
            curator::explain(&mut k, dir, task, port.parse()?, model)?
        }
        ("explain", [task, port, model, concept]) => {
            curator::check_concept(&mut k, dir, task, port.parse()?, model, concept.parse()?)?
        }
        ("receipt", [id]) => json!(target::recorded(dir, id)?),
        ("switch", [id]) => json!(change(dir, Change::Switch(id.parse()?))?),
        ("turnover", [id]) => json!(change(dir, Change::Turnover(id.parse()?))?),
        ("builder", [value]) => {
            let state = match value.as_str() {
                "yes" => Some(true),
                "no" => Some(false),
                "unknown" => None,
                _ => return Err(HELP.into()),
            };
            let current = change(dir, Change::Builder(state))?;
            // A new independent fact may resolve the latest dirty assertion.
            // Only the relevant task is rechecked, never its business action.
            let follow_up = refresh_builder(&mut k, dir);
            json!({"catalog":current, "checked":follow_up.as_ref().ok(),
                   "review_error":follow_up.err().as_ref().map(code)})
        }
        ("add", [file]) => json!(change(dir, Change::Add(input(file)?))?),
        ("serve", [] | [_] | [_, _, _]) => {
            let port = rest
                .first()
                .map(|x| x.parse::<u16>())
                .transpose()?
                .unwrap_or(0);
            let actor = format!("agent-page-{}", nonce()?);
            let assistant = match rest {
                [_, local, model] => Some(assistant::Local::new(local.parse()?, model)?),
                _ => None,
            };
            let (_, key) = issue(dir, &mut k, &actor, Scope::Page, 8 * 3600, None)?;
            let handle = page::Page {
                dir: dir.to_owned(),
                key,
                assistant,
            };
            let result =
                server::listen(k, Value::Null, Some(folder.clone()), port, Some(handle)).await;
            let mut k = open_workspace(folder)?;
            revoke(dir, &mut k, &actor)?;
            return result;
        }
        _ => return Err(HELP.into()),
    };
    println!("{value}");
    Ok(())
}
