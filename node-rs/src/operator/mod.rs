//! Signed, self-contained local node operator.
mod device;
mod files;
mod filter;
mod mesh;
mod process;
mod release;
mod renewal;
mod service;
use crate::{
    now,
    state_io::{Result, bad},
    support::*,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use device::Config;
use files::*;
use mesh::Snapshot;
pub use release::pack;
use release::{Installation, Manifest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::{Duration, Instant},
};
#[derive(Clone)]
struct App {
    root: PathBuf,
    bin: PathBuf,
}
impl App {
    fn id(&self) -> &str {
        self.bin
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
    }
    fn net(&self) -> PathBuf {
        self.root.join("device/network")
    }
    fn actions(&self, cmd: &str, args: &[&str], m: &Manifest) -> Result<Value> {
        match (cmd, args) {
            ("create", [_, _, _, _, _, _, ..]) | ("join", [_, _, _, _, ..]) => {
                self.initialize(args, cmd == "create")
            }
            ("reissue", []) => self.issue(&self.root.join("device")),
            ("approve", [_, _, _]) => self.admit(args),
            ("inspect", [_, _]) => self.call("pair-inspect", args),
            ("adopt-address", [head]) => self.adopt(head),
            ("provision-publisher", [head]) => self.provision(head),
            ("export", [file]) => self.export(Path::new(file)),
            ("retirement-receipt", [file]) => {
                publish(Path::new(file), &serde_json::to_vec(&self.call(cmd, &[])?)?)?;
                Ok(json!({"state":"receipt_exported","revocation_proven":false}))
            }
            ("confirm-retirement", [_, _, _]) => self.call(cmd, args),
            ("accept", [file, head]) => self.call(
                "pair-accept",
                &[
                    file,
                    head,
                    device::path(&self.root.join("device/application.json"))?,
                ],
            ),
            ("import", [_, _]) => {
                self.call("status", &[])?;
                self.call("install", args)
            }
            ("service-file", [p]) => self.service_file(Path::new(p)),
            ("listener", [a]) => self.listener(a),
            ("doctor", []) => {
                self.self_test()?;
                let mut v = self.status(m)?;
                v["bundle_verified"] = json!(true);
                Ok(v)
            }
            ("start" | "stop" | "restart", []) => {
                if cmd != "start" {
                    self.stop()?
                }
                if cmd != "stop" {
                    self.start()?
                }
                let v = self.status(m)?;
                if cmd != "stop" && v["state"] != "ready_local" {
                    return Err(bad("node readiness changed, inspect status"));
                }
                Ok(v)
            }
            ("confirm" | "probe" | "verify" | "sample" | "path", [_])
            | ("sync" | "recover" | "publications" | "discovery" | "members", [])
            | ("allow-sample" | "retirement" | "members-since", [_, _]) => {
                if !matches!(cmd, "allow-sample" | "recover" | "retirement") {
                    self.config()?;
                }
                self.call(cmd, args)
            }
            ("managers" | "publishers", [_, _, ..])
            | ("contacts" | "retire", [_])
            | ("move", [_, _])
            | ("renew", []) => self.change(cmd, args),
            _ => Err(bad("unknown operation or argument count, see --help")),
        }
    }
}
pub fn run(args: Vec<String>) -> Result<Value> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let dir = parent(&exe);
    let Some((cmd, params)) = args.split_first() else {
        print!("{}", include_str!("help.txt"));
        return Ok(Value::Null);
    };
    #[cfg(target_os = "linux")]
    if cmd == "__supervised" {
        return process::bound_exec(dir, params);
    }
    let args = params.iter().map(String::as_str).collect::<Vec<_>>();
    let (cmd, args) = (cmd.as_str(), args.as_slice());
    match (cmd, args) {
        ("--help" | "help", _) => {
            print!("{}", include_str!("help.txt"));
            return Ok(Value::Null);
        }
        ("--version", _) => {
            println!("ClusterPilot Node API 1");
            return Ok(Value::Null);
        }
        ("install", [root, pin]) => return release::install(dir, Path::new(root), pin),
        ("signing-key", [p]) => return release::generate(Path::new(p)),
        ("sign-release", [p, key, n, target]) => {
            return release::sign(Path::new(p), Path::new(key), n, target);
        }
        _ => {}
    }
    let a = App {
        bin: dir.into(),
        root: parent(parent(dir)).into(),
    };
    let mut info = a
        .metadata()
        .map_err(|_| bad("use the installed cpilot executable, or see --help"))?;
    if info.removed {
        return Err(bad("uninstalled, restore the same verified package first"));
    }
    match (cmd, args) {
        ("upgrade" | "repair", [src]) => return a.maintenance(cmd, Path::new(src)),
        ("rollback", []) | ("uninstall", ["keep-state"]) => {
            return a.maintenance(cmd, Path::new(""));
        }
        _ => {}
    }
    let (_admin, _proposal);
    if cmd != "run" {
        _admin = lock(&a.root.join("admin.lock"))?;
        if matches!(
            cmd,
            "approve"
                | "accept"
                | "import"
                | "sync"
                | "recover"
                | "managers"
                | "publishers"
                | "contacts"
                | "move"
                | "retire"
                | "renew"
        ) {
            _proposal = lock(&a.root.join("proposal.lock"))?;
        }
        info = a.metadata()?;
        if info.removed {
            return Err(bad("installation changed"));
        }
        a.recover(&info)?;
        if info.active != a.id() {
            return Err(bad(
                "recovered interrupted release switch, retry with active executable",
            ));
        }
    }
    let m = a.check(&info.pin)?;
    match (cmd, args) {
        ("run", []) => {
            if fs::read_link(a.root.join("current"))? != Path::new("releases").join(a.id()) {
                return Err(bad("run only active release"));
            }
            return a.supervise(info);
        }
        ("status", []) => return a.status(&m),
        ("sample-status", []) => return a.history(),
        _ => {}
    }
    let result = a.actions(cmd, args, &m);
    let mut fields = json!({"ok":result.is_ok()});
    if let Ok(v) = &result {
        for k in [
            "state",
            "outcome",
            "device",
            "incarnation",
            "request_id",
            "version",
            "at_unix",
            "allowed",
            "decided",
            "approved_by",
            "retirement_delivery",
        ] {
            if let Some(value) = v.get(k) {
                fields[k] = value.clone()
            }
        }
        if let Some(f) = v.get("fingerprint") {
            fields["request"] = f.clone()
        }
    }
    if a.audit(cmd, &fields).is_err() && result.is_ok() {
        return Err(bad(
            "operation may have completed, audit unavailable, inspect status",
        ));
    }
    result
}
