//! Local development host. Only the terminal chooses a new, non-production
//! workspace or a temporary fixture. HTTP never opens an arbitrary path.
use clusterpilot_node::cognition::*;
use ontobraid_studio::{Pi, open_workspace};
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "world/pilot/mod.rs"]
mod pilot;
#[path = "../src/projects.rs"]
mod projects;
#[path = "world/server.rs"]
mod server;

// Reuse the node's fixed Git reference reader, including its path checks.
fn valid_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn ctx(subject: &'static str, task: &'static str, now: i64) -> Context<'static> {
    Context { subject, task, now }
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time")
        .as_secs() as i64
}
fn policy(subject: &str) -> Policy {
    Policy {
        subject: subject.into(),
        version: 1,
        issued: 1,
        until: i64::MAX,
        objects: None,
        relations: None,
        fields: None,
        wiki: true,
        evidence: true,
        write: subject != "viewer",
        editable: None,
        confirm: false,
        audit: matches!(subject, "registry" | "reviewer"),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, rest @ ..] if cmd == "pilot" => pilot::command(rest).await,
        [cmd] if cmd == "read-tools" => {
            let descriptions: Value = serde_json::from_str(READ_TOOL_DESCRIPTIONS_ZH)?;
            println!("{descriptions}");
            Ok(())
        }
        _ => ontobraid_studio::run(root(), &args).await,
    }
}
