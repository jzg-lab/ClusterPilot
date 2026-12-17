//! Linux project-v1 maintenance. One immutable release serves the controller,
//! local UI, Pi extension and gateway. Credentials, grants and mutable state are
//! never release files. An unrecognised installation is left alone.
mod bundle;
use crate::{
    gateway::{atomic, random},
    receipts,
    web_release::{command, read_regular, regular, sha, trusted_dir},
};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, Permissions},
    io,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::{sleep, timeout};

const TOOL: &str = "clusterpilot-project-maintenance";
const HOME: &str = "/opt/clusterpilot-project";
const RELEASES: &str = "/opt/clusterpilot-project/releases";
const LIVE: &str = "/opt/clusterpilot-project/current";
const PENDING: &str = "/opt/clusterpilot-project/pending.json";
const CONFIRMED: &str = "/opt/clusterpilot-project/confirmed.json";
const WINDOW: &str = "/run/clusterpilot-project-window";
const SYSTEM: &str = "/etc/systemd/system";
const CHAT: &str = "/var/lib/clusterpilot-agent/web-chat.sqlite3";
const OWNER: &str = "/var/lib/clusterpilot-web/owner.json";
const LEDGER: &str = "/var/lib/clusterpilot-receipts/BC.sqlite3";
const APP: &str = "/opt/clusterpilot";
const LINKS: &[(&str, &str)] = &[
    ("/opt/clusterpilot/bin/clusterpilot", "A/bin/clusterpilot"),
    (
        "/opt/clusterpilot/bin/clusterpilot-ui",
        "A/bin/clusterpilot-ui",
    ),
    ("/opt/clusterpilot/ui", "A/ui"),
    (
        "/opt/clusterpilot/agent/clusterpilot.ts",
        "A/pi/clusterpilot.ts",
    ),
    ("/opt/clusterpilot-web", "web"),
];

struct Unit {
    name: &'static str,
    binary: &'static str,
    body: &'static [u8],
}
impl Unit {
    fn source(&self) -> String {
        let part = if self.binary.starts_with("web/") {
            "web"
        } else {
            "A"
        };
        format!("{part}/systemd/{}", self.name)
    }
    fn path(&self) -> PathBuf {
        Path::new(SYSTEM).join(self.name)
    }
    fn enabled(&self) -> PathBuf {
        Path::new(SYSTEM)
            .join("multi-user.target.wants")
            .join(self.name)
    }
}
const UNITS: &[Unit] = &[
    Unit {
        name: "clusterpilot-controller.service",
        binary: "A/bin/clusterpilot",
        body: include_bytes!("../../deploy/peer/clusterpilot-controller.service"),
    },
    Unit {
        name: "clusterpilot-ui.service",
        binary: "A/bin/clusterpilot-ui",
        body: include_bytes!("../../ui/clusterpilot-ui.service"),
    },
    Unit {
        name: "clusterpilot-web.service",
        binary: "web/clusterpilot-web",
        body: include_bytes!("../../deploy/web/clusterpilot-web.service"),
    },
];

fn require(ok: bool, message: &'static str) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other(message))
    }
}
fn present(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
fn ensure_dir(path: &Path) -> io::Result<()> {
    if !present(path)? {
        fs::create_dir(path)?;
        fs::set_permissions(path, Permissions::from_mode(0o755))?;
        sync_parent(path)?;
    }
    trusted_dir(path)
}
fn sync_parent(path: &Path) -> io::Result<()> {
    File::open(path.parent().unwrap())?.sync_all()
}
fn remove(path: &Path) -> io::Result<()> {
    if present(path)? {
        fs::remove_file(path)?;
        sync_parent(path)?;
    }
    Ok(())
}
fn change_link(path: &Path, target: &Path) -> io::Result<()> {
    let tmp = tempfile::tempdir_in(path.parent().unwrap())?;
    let new = tmp.path().join("new");
    symlink(target, &new)?;
    fs::rename(new, path)?;
    sync_parent(path)
}
fn is_link(path: &Path, expected: &Path) -> io::Result<()> {
    require(
        path.symlink_metadata()?.uid() == 0 && fs::read_link(path)? == expected,
        "unrecognized installation link",
    )
}
fn release(pin: &str) -> io::Result<PathBuf> {
    require(bundle::digest_id(pin), "invalid project release identity")?;
    Ok(Path::new(RELEASES).join(pin))
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Record {
    version: String,
    previous: Option<String>,
    nonce: String,
}
impl Record {
    fn new(version: &str, previous: Option<String>) -> io::Result<Self> {
        let record = Self {
            version: version.into(),
            previous,
            nonce: sha(&random::<32>()?),
        };
        record.check()?;
        Ok(record)
    }
    fn check(&self) -> io::Result<()> {
        require(
            bundle::digest_id(&self.version)
                && bundle::digest_id(&self.nonce)
                && self
                    .previous
                    .as_ref()
                    .is_none_or(|v| bundle::digest_id(v) && v != &self.version),
            "invalid or repeated project release",
        )
    }
    fn load(path: &str) -> io::Result<Option<Self>> {
        let path = Path::new(path);
        if !present(path)? {
            return Ok(None);
        }
        require(
            regular(path)?.mode() & 0o7777 == 0o600,
            "untrusted release record",
        )?;
        let record: Self = serde_json::from_slice(&read_regular(path, 4096)?)?;
        record.check()?;
        Ok(Some(record))
    }
    fn timer(&self) -> String {
        format!("clusterpilot-restore-project-{}", &self.nonce[..24])
    }
    async fn arm(&self) -> io::Result<()> {
        let exe = release(&self.version)?.join(TOOL);
        command(
            &[
                "systemd-run",
                "--quiet",
                "--collect",
                "--on-active=12m",
                "--timer-property=AccuracySec=1s",
                &format!("--unit={}", self.timer()),
                exe.to_str().unwrap(),
                "timeout",
                &self.nonce,
            ],
            30,
        )
        .await?;
        self.armed().await
    }
    async fn armed(&self) -> io::Result<()> {
        command(
            &["systemctl", "is-active", &format!("{}.timer", self.timer())],
            15,
        )
        .await?;
        Ok(())
    }
    async fn stop_timer(&self) -> io::Result<()> {
        command(
            &["systemctl", "stop", &format!("{}.timer", self.timer())],
            20,
        )
        .await?;
        Ok(())
    }
    fn save(&self, path: &str) -> io::Result<()> {
        self.check()?;
        atomic(Path::new(path), &serde_json::to_vec(self)?)
    }
}

// A short shared lock covers admission through SQLite commit. The maintenance
// writer owns the exclusive lock while checking for outstanding Pi work.
// Existing requests can still be looked up during a change.
pub(crate) fn admission_lock() -> io::Result<Option<File>> {
    if std::env::var_os("CLUSTERPILOT_PROJECT_MANAGED").is_none() {
        return Ok(None);
    }
    let file = File::open(HOME)?;
    file.try_lock_shared().map_err(io::Error::from)?;
    require(!present(Path::new(PENDING))?, "release pending")?;
    Ok(Some(file))
}

fn idle(first: bool) -> io::Result<()> {
    let path = Path::new(CHAT);
    if first && !present(path)? {
        return Ok(());
    }
    private_state(path)?;
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| io::Error::other("conversation history unavailable"))?;
    let busy: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM turns WHERE state='working')",
            [],
            |r| r.get(0),
        )
        .map_err(|_| io::Error::other("cannot check active Pi conversation"))?;
    require(!busy, "wait for the active Pi conversation")
}
fn private_state(path: &Path) -> io::Result<()> {
    let m = path.symlink_metadata()?;
    require(
        m.is_file() && m.nlink() == 1 && m.mode() & 0o7777 == 0o600,
        "private state permissions changed",
    )
}
fn prerequisites() -> io::Result<()> {
    trusted_dir(Path::new(APP))?;
    trusted_dir(Path::new("/etc/clusterpilot"))?;
    trusted_dir(Path::new("/etc/clusterpilot/controller"))?;
    for file in [
        "controller/settings.json",
        "web-bind.conf",
        "inventory.token",
        "agent.token",
        "ui.token",
    ] {
        let m = regular(&Path::new("/etc/clusterpilot").join(file))?;
        require(
            m.len() > 0 && m.mode() & 0o7007 == 0,
            "missing or public service configuration",
        )?;
    }
    let agent = Path::new("/var/lib/clusterpilot-agent").symlink_metadata()?;
    require(
        agent.is_dir()
            && (agent.uid(), agent.gid()) == receipts::agent_account()?
            && agent.mode() & 0o077 == 0,
        "review UI state owner and mode",
    )?;
    if present(Path::new(OWNER))? {
        private_state(Path::new(OWNER))?;
    }
    Ok(())
}

fn managed_links() -> Vec<(PathBuf, PathBuf)> {
    let mut links = LINKS
        .iter()
        .map(|(dest, src)| (PathBuf::from(dest), Path::new(LIVE).join(src)))
        .collect::<Vec<_>>();
    for unit in UNITS {
        links.push((unit.path(), Path::new(LIVE).join(unit.source())));
        links.push((unit.enabled(), unit.path()));
    }
    links
}
#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Empty,
    Installed,
    Partial,
}
fn check_links(layout: Layout) -> io::Result<()> {
    for (path, target) in managed_links() {
        trusted_dir(path.parent().unwrap())?;
        if present(&path)? {
            require(
                layout != Layout::Empty,
                "existing installation needs separate migration",
            )?;
            is_link(&path, &target)?;
        } else {
            require(
                layout != Layout::Installed,
                "incomplete project installation",
            )?;
        }
    }
    for unit in UNITS {
        for base in [
            SYSTEM,
            "/run/systemd/system",
            "/usr/lib/systemd/system",
            "/usr/local/lib/systemd/system",
        ] {
            let unit_path = Path::new(base).join(unit.name);
            require(
                (base == SYSTEM || !present(&unit_path)?)
                    && !present(&unit_path.with_extension("service.d"))?,
                "existing unit or override needs separate migration",
            )?;
        }
    }
    Ok(())
}
async fn service(args: &[&str]) -> io::Result<String> {
    let mut cmd = vec!["systemctl"];
    cmd.extend_from_slice(args);
    let bytes = command(&cmd, 45)
        .await
        .map_err(|_| io::Error::other(format!("systemctl {} failed", args.join(" "))))?;
    String::from_utf8(bytes)
        .map(|v| v.trim().to_owned())
        .map_err(|_| io::Error::other("invalid systemctl response"))
}
async fn check_units_empty() -> io::Result<()> {
    for unit in UNITS {
        let loaded = service(&["show", "-p", "LoadState", "--value", unit.name]).await?;
        require(loaded == "not-found", "service name already in use")?;
    }
    Ok(())
}
async fn running(dir: &Path) -> io::Result<()> {
    for unit in UNITS {
        service(&["is-active", unit.name]).await?;
        require(
            service(&["show", "-p", "DropInPaths", "--value", unit.name])
                .await?
                .is_empty(),
            "unexpected systemd override",
        )?;
        let pid = service(&["show", "-p", "MainPID", "--value", unit.name])
            .await?
            .parse::<u32>()
            .map_err(|_| io::Error::other("unknown service PID"))?;
        require(
            pid > 1 && fs::read_link(format!("/proc/{pid}/exe"))? == dir.join(unit.binary),
            "unexpected running executable",
        )?;
    }
    private_state(Path::new(OWNER))?;
    private_state(Path::new(CHAT))?;
    let socket = Path::new("/run/clusterpilot-web/owner.sock");
    use std::os::unix::fs::FileTypeExt;
    let meta = socket.symlink_metadata()?;
    require(
        meta.file_type().is_socket() && meta.mode() & 0o7777 == 0o600,
        "gateway control socket missing or unsafe",
    )?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3))
        .build()
        .map_err(io::Error::other)?;
    for (url, status) in [
        ("http://127.0.0.1:7410/v1/nodes", 401),
        ("http://127.0.0.1:7412/", 200),
    ] {
        let reply = client
            .get(url)
            .send()
            .await
            .map_err(|_| io::Error::other("local interface unavailable"))?;
        require(
            reply.status().as_u16() == status,
            "unexpected local interface response",
        )?;
    }
    Ok(())
}
// A service manager may have started every process while its local sockets
// and private state are still being created. Never repeat an activation.
async fn ready() -> io::Result<()> {
    timeout(Duration::from_secs(20), async {
        loop {
            if Path::new(OWNER).try_exists()?
                && Path::new(CHAT).try_exists()?
                && Path::new("/run/clusterpilot-web/owner.sock").try_exists()?
                && tokio::net::TcpStream::connect("127.0.0.1:7410")
                    .await
                    .is_ok()
                && tokio::net::TcpStream::connect("127.0.0.1:7412")
                    .await
                    .is_ok()
            {
                return Ok(());
            }
            for unit in UNITS {
                service(&["is-active", unit.name]).await?;
            }
            sleep(Duration::from_millis(300)).await;
        }
    })
    .await
    .map_err(|_| io::Error::other("service startup timed out"))?
}
async fn verify_active(version: &str) -> io::Result<()> {
    let dir = release(version)?;
    bundle::verify(&dir, version)?;
    check_links(Layout::Installed)?;
    is_link(Path::new(LIVE), &dir)?;
    prerequisites()?;
    running(&dir).await
}
async fn start(version: &str) -> io::Result<()> {
    let dir = release(version)?;
    change_link(Path::new(LIVE), &dir)?;
    for (path, target) in managed_links() {
        if !present(&path)? {
            symlink(target, &path)?;
            sync_parent(&path)?;
        } else {
            is_link(&path, &target)?;
        }
    }
    service(&["daemon-reload"]).await?;
    for unit in UNITS {
        service(&["start", unit.name]).await?;
    }
    ready().await?;
    verify_active(version).await
}
async fn stop() -> io::Result<()> {
    for unit in UNITS.iter().rev() {
        if present(&unit.path())? {
            let state = service(&["show", "-p", "LoadState", "--value", unit.name]).await?;
            if state != "not-found" {
                service(&["stop", unit.name]).await?;
            }
        }
    }
    Ok(())
}
fn validate_active(rec: &Record) -> io::Result<()> {
    let path = Path::new(LIVE);
    if !present(path)? {
        return require(rec.previous.is_none(), "current release link missing");
    }
    let target = fs::read_link(path)?;
    if target == release(&rec.version)? {
        return is_link(path, &target);
    }
    let previous = rec
        .previous
        .as_ref()
        .ok_or_else(|| io::Error::other("unexpected active version"))?;
    is_link(path, &release(previous)?)
}
async fn restore(rec: &Record) -> io::Result<()> {
    // Allow recovery from every intermediate step. Never restart a different
    // installation, replay old configuration or roll back a grant database.
    validate_active(rec)?;
    check_links(if rec.previous.is_some() {
        Layout::Installed
    } else {
        Layout::Partial
    })?;
    if let Some(previous) = &rec.previous {
        bundle::verify(&release(previous)?, previous)?;
    }
    atomic(Path::new(WINDOW), rec.nonce.as_bytes())?;
    stop().await?;
    if let Some(previous) = &rec.previous {
        start(previous).await?;
        if Record::load(CONFIRMED)?.is_none_or(|r| r.version != *previous) {
            Record::new(previous, None)?.save(CONFIRMED)?;
        }
    } else {
        for (path, _) in managed_links().into_iter().rev() {
            remove(&path)?;
        }
        remove(Path::new(LIVE))?;
        remove(Path::new(CONFIRMED))?;
        service(&["daemon-reload"]).await?;
    }
    remove(Path::new(PENDING))?;
    remove(Path::new(WINDOW))?;
    Ok(())
}

async fn activate(pin: &str) -> io::Result<()> {
    require(
        Record::load(PENDING)?.is_none(),
        "another release is awaiting confirmation",
    )?;
    let previous = Record::load(CONFIRMED)?.map(|r| r.version);
    let first = previous.is_none();
    let rec = Record::new(pin, previous)?;
    bundle::verify(&release(pin)?, pin)?;
    if first {
        ensure_dir(Path::new(APP))?;
    }
    prerequisites()?;
    if let Some(previous) = &rec.previous {
        verify_active(previous).await?;
    } else {
        require(
            !present(Path::new(LIVE))?,
            "unrecognized active installation",
        )?;
        for dir in [
            "/opt/clusterpilot/bin",
            "/opt/clusterpilot/agent",
            "/etc/systemd/system/multi-user.target.wants",
        ] {
            ensure_dir(Path::new(dir))?;
        }
        check_links(Layout::Empty)?;
        check_units_empty().await?;
    }
    idle(first)?;
    rec.arm().await?;
    if let Err(error) = rec.save(PENDING) {
        let _ = rec.stop_timer().await;
        return Err(error);
    }
    let outcome = async {
        atomic(Path::new(WINDOW), rec.nonce.as_bytes())?;
        if !first {
            stop().await?;
        }
        start(pin).await?;
        rec.armed().await
    }
    .await;
    if let Err(error) = outcome {
        restore(&rec)
            .await
            .map_err(|restore| io::Error::other(format!("{error}. Recovery pending: {restore}")))?;
        let _ = rec.stop_timer().await;
        return Err(io::Error::other(format!(
            "{error}. Restored previous installation"
        )));
    }
    println!(
        "Confirmation required within 12 minutes. Protection: {}.timer",
        rec.timer()
    );
    Ok(())
}

async fn confirm(rec: &Record) -> io::Result<()> {
    verify_active(&rec.version).await?;
    rec.armed().await?;
    require(
        read_regular(Path::new(WINDOW), 128)? == rec.nonce.as_bytes(),
        "restart requires recovery",
    )?;
    // The durable removal of pending is the commit point. Stale callbacks
    // check the nonce under the same lock and cannot undo a later decision.
    rec.save(CONFIRMED)?;
    remove(Path::new(PENDING))?;
    remove(Path::new(WINDOW))?;
    rec.stop_timer().await
}

async fn operate(action: &str, pin: &str, timeout_nonce: Option<&str>) -> io::Result<()> {
    let pending = Record::load(PENDING)?;
    if let Some(nonce) = timeout_nonce {
        if let Some(r) = pending
            && r.version == pin
            && nonce == r.nonce
        {
            restore(&r).await?;
        }
        return Ok(());
    }
    if action == "activate" {
        return activate(pin).await;
    }
    let rec = pending
        .clone()
        .or(Record::load(CONFIRMED)?)
        .ok_or_else(|| io::Error::other("no active release"))?;
    require(
        rec.version == pin,
        "use the active or pending release directory",
    )?;
    match action {
        "verify" => {
            verify_active(pin).await?;
            if pending.is_some() {
                rec.armed().await?;
            }
        }
        "confirm" if pending.is_some() => confirm(&rec).await?,
        "rollback" => {
            if pending.is_none() {
                require(rec.previous.is_some(), "no earlier confirmed release")?;
                check_links(Layout::Installed)?;
                is_link(Path::new(LIVE), &release(pin)?)?;
                idle(false)?;
                rec.save(PENDING)?;
            }
            restore(&rec).await?;
            let _ = rec.stop_timer().await;
        }
        "publish" if pending.is_none() => {
            verify_active(pin).await?;
            let ledger = Path::new(LEDGER);
            trusted_dir(ledger.parent().unwrap())?;
            let rows = receipts::publish_to(ledger, Path::new(APP), receipts::agent_group()?)?;
            println!("Owner history rows: {rows}");
        }
        _ => return Err(io::Error::other("invalid action for this release state")),
    }
    Ok(())
}

pub async fn run(args: &[String]) -> io::Result<()> {
    const USAGE: &str = "usage: clusterpilot-project-maintenance stage MANIFEST_SHA256 | activate | verify | confirm | rollback | publish";
    let (action, arg) = match args {
        [action]
            if matches!(
                action.as_str(),
                "activate" | "verify" | "confirm" | "rollback" | "publish"
            ) =>
        {
            (action.as_str(), None)
        }
        [action, arg]
            if matches!(action.as_str(), "stage" | "timeout") && bundle::digest_id(arg) =>
        {
            (action.as_str(), Some(arg.as_str()))
        }
        _ => return Err(io::Error::other(USAGE)),
    };
    require(
        cfg!(all(target_os = "linux", target_arch = "x86_64"))
            && rustix::process::geteuid().is_root(),
        "Linux x86_64 administrator required",
    )?;
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| io::Error::other("missing bundle root"))?;
    require(dir.join(TOOL) == exe, "unexpected maintenance executable")?;
    for path in dir.ancestors() {
        trusted_dir(path)?;
    }
    regular(&exe)?;
    trusted_dir(Path::new("/opt"))?;
    trusted_dir(Path::new(SYSTEM))?;
    if action == "stage" {
        ensure_dir(Path::new(HOME))?;
        ensure_dir(Path::new(RELEASES))?;
    }
    trusted_dir(Path::new(HOME))?;
    trusted_dir(Path::new(RELEASES))?;
    let lock = File::open(HOME)?;
    lock.lock()?;
    if action == "stage" {
        let installed = bundle::stage(dir, arg.unwrap(), Path::new(RELEASES))?;
        println!("Staged {}", installed.display());
    } else {
        let pin = dir.file_name().and_then(|s| s.to_str()).unwrap_or("");
        require(
            dir == release(pin)?,
            "use the installed maintenance executable",
        )?;
        operate(action, pin, arg).await?;
        println!("Project release {pin} {action} OK");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_release_cannot_reference_itself_or_a_path() {
        let version = "a".repeat(64);
        assert!(Record::new(&version, Some(version.clone())).is_err());
        assert!(Record::new(&version, Some("../foreign".into())).is_err());
        assert!(release("").is_err());
        let first = Record::new(&version, None).unwrap();
        let again = Record::new(&version, None).unwrap();
        assert_ne!(first.timer(), again.timer());
    }
    #[test]
    fn activation_never_switches_owner_state_or_host_authority() {
        for (target, _) in managed_links() {
            assert!(!target.starts_with("/var") && !target.starts_with("/etc/clusterpilot"));
            assert!(!target.ends_with("clusterpilot-agent"));
        }
        for unit in UNITS {
            let body = std::str::from_utf8(unit.body).unwrap();
            assert!(body.contains(&format!("ConditionPathExists=|!{PENDING}")));
            assert!(body.contains(&format!("ConditionPathExists=|{WINDOW}")));
        }
    }
}
