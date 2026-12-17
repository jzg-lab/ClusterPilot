//! Synchronous supervisor, no fork hooks. On Linux a short re-exec sets
//! PDEATHSIG in the child, then checks that the parent still exists.
use super::*;
use rustix::process::{Pid, Signal, kill_process};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    io::{Read, Write},
    process::{Child, Stdio},
};
pub fn command(path: impl AsRef<Path>) -> Command {
    let mut c = Command::new(path.as_ref());
    c.env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LANG", "C")
        .env("RUST_LOG", "error")
        .env("TOKIO_WORKER_THREADS", "2")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}
#[cfg(target_os = "linux")]
pub fn bound_exec(dir: &Path, args: &[String]) -> Result<Value> {
    use std::os::unix::process::CommandExt;
    let [pid, bin, rest @ ..] = args else {
        return Err(bad("invalid child request"));
    };
    rustix::process::set_parent_process_death_signal(Some(Signal::KILL))?;
    let parent = rustix::process::getppid().ok_or_else(|| bad("missing supervisor"))?;
    if parent.as_raw_nonzero().get().to_string() != *pid
        || !matches!(bin.as_str(), "clusterpilot-network" | "easytier-core")
    {
        return Err(bad("supervisor changed"));
    }
    Err(Command::new(dir.join(bin)).args(rest).exec())
}
pub fn child(app: &App, name: &str) -> Command {
    if cfg!(target_os = "linux") {
        let mut c = command(app.bin.join("cpilot"));
        c.arg("__supervised")
            .arg(std::process::id().to_string())
            .arg(name);
        c
    } else {
        command(app.bin.join(name))
    }
}
pub fn stop(p: &mut Child) {
    if !matches!(p.try_wait(), Ok(None)) {
        return;
    }
    if let Some(pid) = Pid::from_raw(p.id() as i32) {
        let _ = kill_process(pid, Signal::INT);
    }
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        if matches!(p.try_wait(), Ok(Some(_))) {
            return;
        }
        sleep(Duration::from_millis(20))
    }
    let _ = p.kill();
    let _ = p.wait();
}
pub fn output(
    c: &mut Command,
    secs: u64,
    input: Option<&[u8]>,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<u8>> {
    if input.is_some() {
        c.stdin(Stdio::piped());
    }
    let mut p = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let mut stdout = p.stdout.take().unwrap();
    let mut stderr = p.stderr.take().unwrap();
    let end = Instant::now() + Duration::from_secs(secs);
    std::thread::scope(|scope| {
        let reader = scope.spawn(move || {
            let mut out = Vec::new();
            stdout
                .by_ref()
                .take((4 << 20) + 1)
                .read_to_end(&mut out)
                .map(|_| out)
        });
        let msg = scope.spawn(move || {
            let mut b = Vec::new();
            let _ = stderr.by_ref().take(4096).read_to_end(&mut b);
            b
        });
        if let Some(input) = input {
            let mut stdin = p.stdin.take().unwrap();
            scope.spawn(move || {
                let _ = stdin.write_all(input);
            });
        }
        let status = loop {
            if let Some(status) = p.try_wait()? {
                break status;
            }
            if Instant::now() >= end || cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                let _ = p.kill();
                let _ = p.wait();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "timed out, inspect status before retrying",
                ));
            }
            sleep(Duration::from_millis(4));
        };
        let data = reader.join().unwrap()?;
        let msg = msg.join().unwrap();
        if !status.success() {
            if msg.starts_with(b"network operation") && msg.len() < 200 {
                return Err(bad(String::from_utf8_lossy(&msg).trim()));
            }
            return Err(bad("local component failed"));
        }
        if data.len() > 4 << 20 {
            return Err(bad("output too large"));
        }
        Ok(data)
    })
}
impl App {
    pub fn invoke(
        &self,
        dir: &Path,
        action: &str,
        args: &[&str],
        cancel: Option<&AtomicBool>,
        limit: u64,
    ) -> Result<Value> {
        let mut cmd = if action == "auto-renew" {
            child(self, "clusterpilot-network")
        } else {
            command(self.bin.join("clusterpilot-network"))
        };
        let secs = match action {
            "approve" | "pair-admit" | "recover" | "auto-renew" => 75,
            "verify" => 22,
            _ => 12,
        };
        let out = output(
            cmd.arg(action).arg(dir).args(args),
            limit.min(secs),
            None,
            cancel,
        )
        .map_err(|e| std::io::Error::new(e.kind(), format!("{action}: {e}")))?;
        serde_json::from_slice(&out).map_err(|_| bad("invalid network engine response"))
    }
    pub fn engine(&self, dir: &Path, action: &str, args: &[&str]) -> Result<Value> {
        self.invoke(dir, action, args, None, 75)
    }
    pub fn call(&self, action: &str, args: &[&str]) -> Result<Value> {
        self.engine(&self.net(), action, args)
    }
    pub fn self_test(&self) -> Result<()> {
        if self.engine(&self.root, "node-api", &[])?["schema"] != 1 {
            return Err(bad("network engine self-check failed"));
        }
        for name in ["cpilot", "easytier-core", "easytier-cli"] {
            let out = output(command(self.bin.join(name)).arg("--version"), 8, None, None)?;
            let v = String::from_utf8_lossy(&out);
            if !(if name == "cpilot" {
                v.trim() == "ClusterPilot Node API 1"
            } else {
                v.contains("2.6.4-8428a89d")
            }) {
                return Err(bad("component incompatible with this package"));
            }
        }
        Ok(())
    }
}
