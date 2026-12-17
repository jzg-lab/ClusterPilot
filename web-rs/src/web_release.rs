//! Root-only static-site release switch for the Rust web12 asset release.
//!
//! The staged binary and the rollback timer use this same implementation.
//! It never edits the gateway service, owner database, publisher registry or
//! network policy. The only live switch is /opt/clusterpilot-web.
use ring::digest::{SHA256, digest};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

const RELEASES: &str = "/opt/clusterpilot-releases";
const STAGE_NAME: &str = "20261216-r12-globe2";
const PREVIOUS_NAME: &str = "20261214-web11-globe1";
const WEB_NAME: &str = "20261216-web12-globe2";
const SITE: &str = "/opt/clusterpilot-web";
const SERVICE: &str = "clusterpilot-web.service";
const TIMER: &str = "clusterpilot-protect-web12-globe2";
const CATALOG: &str = "/etc/clusterpilot/exit/catalog.json";
const PROJECTION: &str = "/etc/systemd/system/clusterpilot-publication.service";
const PUBLISHERS: &str = "/var/lib/clusterpilot-web/publishers.json";
const POLICY: &str = "/var/lib/clusterpilot-web/links-policy.json";
const FEED: &str = "/run/clusterpilot-publication/approved.signed";
const STATUS: &str = "/etc/systemd/system/clusterpilot-read-status.service";
const SUMMARY: &str = "/run/clusterpilot-read-status/status.json";

const STAGE_FILES: &[&str] = &[
    "clusterpilot-receipts",
    "clusterpilot-web-maintenance",
    "exit-catalog.json",
    "public/index.html",
    "public/style.css",
    "public/static/app.js",
    "public/static/scene.js",
];
const WEB_FILES: &[&str] = &[
    "clusterpilot-web",
    "clusterpilot-web.service",
    "public/index.html",
    "public/style.css",
    "public/static/app.js",
    "public/static/scene.js",
];
const PUBLIC_FILES: &[&str] = &[
    "index.html",
    "style.css",
    "static/app.js",
    "static/scene.js",
];

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "review the web release state")
}

fn require(ok: bool) -> io::Result<()> {
    if ok { Ok(()) } else { Err(invalid()) }
}

pub(super) fn sha(bytes: &[u8]) -> String {
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(super) fn regular(path: &Path) -> io::Result<fs::Metadata> {
    let meta = path.symlink_metadata()?;
    require(
        meta.is_file()
            && !meta.file_type().is_symlink()
            && meta.uid() == 0
            && meta.nlink() == 1
            && meta.mode() & 0o022 == 0
            && path.canonicalize()? == path,
    )?;
    Ok(meta)
}

pub(super) fn trusted_dir(path: &Path) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    require(
        meta.is_dir()
            && !meta.file_type().is_symlink()
            && meta.uid() == 0
            && meta.mode() & 0o022 == 0
            && path.canonicalize()? == path,
    )
}

pub(super) fn read_regular(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    require(regular(path)?.len() <= max as u64)?;
    crate::gateway::read(path, max as u64, 0o022)
}

fn runtime_paths() -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let releases = PathBuf::from(RELEASES);
    (
        releases.join(STAGE_NAME),
        releases.join(PREVIOUS_NAME),
        releases.join(WEB_NAME),
        PathBuf::from(SITE),
    )
}

fn exact_tree(root: &Path, allowed: &[&str]) -> io::Result<()> {
    let mut allowed = allowed.iter().copied().collect::<BTreeSet<_>>();
    allowed.insert("SHA256SUMS");
    let mut found = BTreeSet::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;
            let meta = entry.metadata()?;
            let rel = path
                .strip_prefix(root)
                .map_err(|_| invalid())?
                .to_str()
                .ok_or_else(invalid)?
                .to_owned();
            if file_type.is_dir() {
                require(meta.uid() == 0 && meta.mode() & 0o022 == 0)?;
                pending.push(path);
            } else {
                require(!file_type.is_symlink())?;
                require(allowed.contains(rel.as_str()))?;
                regular(&path)?;
                found.insert(rel);
            }
        }
    }
    require(found == allowed.into_iter().map(str::to_owned).collect())
}

fn parse_manifest(text: &str, files: &[&str]) -> io::Result<BTreeMap<String, String>> {
    let expected = files.iter().copied().collect::<BTreeSet<_>>();
    let mut entries = BTreeMap::new();
    for line in text.lines() {
        let (hash, name) = line.split_once("  ").ok_or_else(invalid)?;
        require(
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                && expected.contains(name),
        )?;
        require(entries.insert(name.to_owned(), hash.to_owned()).is_none())?;
    }
    require(entries.len() == expected.len())?;
    Ok(entries)
}

fn verify_manifest(root: &Path, files: &[&str]) -> io::Result<()> {
    trusted_dir(root)?;
    let manifest = read_regular(&root.join("SHA256SUMS"), 32 * 1024)?;
    let text = std::str::from_utf8(&manifest).map_err(|_| invalid())?;
    for (name, expected_hash) in parse_manifest(text, files)? {
        let bytes = read_regular(&root.join(&name), 256 << 20)?;
        require(sha(&bytes) == expected_hash)?;
        let meta = root.join(&name).symlink_metadata()?;
        if name.starts_with("public/") || name.ends_with(".service") || name == "exit-catalog.json"
        {
            require(meta.mode() & 0o777 == 0o644)?;
        } else {
            require(meta.mode() & 0o111 != 0)?;
        }
    }
    exact_tree(root, files)
}

fn verify_catalog(stage: &Path) -> io::Result<()> {
    let staged = read_regular(&stage.join("exit-catalog.json"), 64 * 1024)?;
    let live_path = Path::new(CATALOG);
    let live_meta = regular(live_path)?;
    require(live_meta.mode() & 0o777 == 0o644)?;
    let live = fs::read(live_path)?;
    require(live == staged)?;
    validate_catalog(&live)
}

fn validate_catalog(raw: &[u8]) -> io::Result<()> {
    let catalog: Value = serde_json::from_slice(raw)?;
    require(catalog["generation"] == 2)?;
    require(catalog["items"].as_array().is_some_and(|items| {
        items.len() == 7
            && items.last().is_some_and(|item| {
                item == &serde_json::json!({
                    "id":"ClusterPilot",
                    "kind":"project",
                    "owner":"Mac",
                    "revision":"",
                    "allowed":[]
                })
            })
    }))
}

fn embedded_unit(template: &[u8], base: &str) -> Vec<u8> {
    String::from_utf8_lossy(template)
        .replace("@BASE@", base)
        .into_bytes()
}

fn check_unit(path: &Path, expected: &[u8]) -> io::Result<()> {
    let meta = regular(path)?;
    require(meta.mode() & 0o777 == 0o644 && fs::read(path)? == expected)
}

pub(super) async fn command(args: &[&str], secs: u64) -> io::Result<Vec<u8>> {
    let (program, rest) = args.split_first().ok_or_else(invalid)?;
    let output = timeout(Duration::from_secs(secs), async {
        Command::new(program)
            .args(rest)
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .env("LANG", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "system operation timed out"))??;
    if !output.status.success() || output.stdout.len() > 1 << 20 {
        return Err(invalid());
    }
    Ok(output.stdout)
}

fn symlink_target(path: &Path) -> io::Result<PathBuf> {
    require(path.symlink_metadata()?.file_type().is_symlink())?;
    path.canonicalize()
}

async fn switch(site: &Path, destination: &Path) -> io::Result<()> {
    let parent = site.parent().ok_or_else(invalid)?;
    let temp = parent.join(format!(".clusterpilot-web-switch-{}", std::process::id()));
    match temp.symlink_metadata() {
        Ok(_) => return Err(invalid()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    symlink(destination, &temp)?;
    if let Err(error) = fs::rename(&temp, site) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    File::open(parent)?.sync_all()?;
    command(&["systemctl", "restart", SERVICE], 30).await?;
    command(&["systemctl", "is-active", SERVICE], 10).await?;
    Ok(())
}

async fn check_status(require_fresh: bool) -> io::Result<()> {
    let releases = Path::new(RELEASES);
    let base = releases.join("20261213-r9");
    trusted_dir(&base)?;
    let expected = embedded_unit(
        include_bytes!("../../deploy/peer/read-status.service.in"),
        base.to_str().ok_or_else(invalid)?,
    );
    check_unit(Path::new(STATUS), &expected)?;
    command(
        &[
            "systemctl",
            "is-enabled",
            Path::new(STATUS)
                .file_name()
                .and_then(|x| x.to_str())
                .ok_or_else(invalid)?,
        ],
        10,
    )
    .await?;
    command(
        &[
            "systemctl",
            "is-active",
            Path::new(STATUS)
                .file_name()
                .and_then(|x| x.to_str())
                .ok_or_else(invalid)?,
        ],
        10,
    )
    .await?;
    if require_fresh {
        for _ in 0..12 {
            if let Ok(meta) = Path::new(SUMMARY).symlink_metadata()
                && meta.is_file()
                && !meta.file_type().is_symlink()
                && meta.nlink() == 1
                && meta.mode() & 0o022 == 0
                && let Ok(bytes) = fs::read(SUMMARY)
                && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
                && let Some(observed) = value["observedAtMs"].as_i64()
                && (-1000..40_000).contains(
                    &((SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_err(|_| invalid())?
                        .as_millis() as i64)
                        - observed),
                )
            {
                return Ok(());
            }
            sleep(Duration::from_secs(1)).await;
        }
        return Err(invalid());
    }
    Ok(())
}

async fn check_projection(require_feed: bool) -> io::Result<()> {
    let releases = Path::new(RELEASES);
    let base = releases.join("20261214-r10");
    trusted_dir(&base)?;
    let expected = embedded_unit(
        include_bytes!("../../deploy/peer/publication.service.in"),
        base.to_str().ok_or_else(invalid)?,
    );
    check_unit(Path::new(PROJECTION), &expected)?;
    let policy = Path::new(POLICY).symlink_metadata()?;
    let publishers = Path::new(PUBLISHERS).symlink_metadata()?;
    require(
        policy.is_file()
            && !policy.file_type().is_symlink()
            && policy.nlink() == 1
            && policy.mode() & 0o777 == 0o600
            && publishers.is_file()
            && !publishers.file_type().is_symlink()
            && publishers.nlink() == 1
            && publishers.mode() & 0o777 == 0o600
            && policy.uid() == publishers.uid()
            && policy.gid() == publishers.gid(),
    )?;
    command(
        &[
            "systemctl",
            "is-enabled",
            "clusterpilot-publication.service",
        ],
        10,
    )
    .await?;
    command(
        &["systemctl", "is-active", "clusterpilot-publication.service"],
        10,
    )
    .await?;
    if require_feed {
        let feed_path = Path::new(FEED);
        let authority_path = Path::new("/var/lib/clusterpilot-admission-monitor/current.signed");
        for _ in 0..15 {
            if let (Ok(feed), Ok(_authority)) = (regular(feed_path), regular(authority_path))
                && feed.uid() == 0
                && feed.gid() == policy.gid()
                && feed.mode() & 0o777 == 0o640
                && fs::read(feed_path)? == fs::read(authority_path)?
            {
                return Ok(());
            }
            sleep(Duration::from_secs(1)).await;
        }
        return Err(invalid());
    }
    Ok(())
}

async fn verify(
    stage: &Path,
    previous: &Path,
    web: &Path,
    site: &Path,
    active: bool,
) -> io::Result<()> {
    verify_manifest(stage, STAGE_FILES)?;
    verify_catalog(stage)?;
    verify_manifest(
        previous,
        &[
            "clusterpilot-web",
            "clusterpilot-web.service",
            "public/index.html",
            "public/style.css",
            "public/static/app.js",
            "public/static/scene.js",
        ],
    )?;
    if web.exists() {
        verify_manifest(web, WEB_FILES)?;
        command(
            &[
                "diff",
                "-qr",
                web.join("public").to_str().ok_or_else(invalid)?,
                stage.join("public").to_str().ok_or_else(invalid)?,
            ],
            15,
        )
        .await?;
        require(fs::read(web.join(SERVICE))? == fs::read(previous.join(SERVICE))?)?;
        require(
            fs::read(web.join("clusterpilot-web"))? == fs::read(previous.join("clusterpilot-web"))?,
        )?;
    }
    require(
        fs::read(previous.join(SERVICE))?
            == fs::read(Path::new("/etc/systemd/system").join(SERVICE))?,
    )?;
    let target = symlink_target(site)?;
    require(target == if active { web } else { previous })?;
    command(&["systemctl", "is-active", SERVICE], 10).await?;
    if active {
        let output = command(
            &["systemctl", "show", "-p", "MainPID", "--value", SERVICE],
            10,
        )
        .await?;
        let pid = std::str::from_utf8(&output)
            .map_err(|_| invalid())?
            .trim()
            .parse::<u32>()
            .map_err(|_| invalid())?;
        require(pid > 1)?;
        require(fs::canonicalize(format!("/proc/{pid}/exe"))? == web.join("clusterpilot-web"))?;
        check_projection(true).await?;
        check_status(true).await?;
    }
    Ok(())
}

fn copy_file(src: &Path, dst: &Path, mode: u32) -> io::Result<()> {
    let bytes = read_regular(src, 256 << 20)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(dst)?;
    file.write_all(&bytes)?;
    file.set_permissions(fs::Permissions::from_mode(mode))?;
    file.sync_all()?;
    Ok(())
}

fn write_manifest(root: &Path, files: &[&str]) -> io::Result<()> {
    let mut output = Vec::new();
    for name in files {
        let bytes = read_regular(&root.join(name), 256 << 20)?;
        writeln!(output, "{}  {name}", sha(&bytes))?;
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(root.join("SHA256SUMS"))?;
    file.write_all(&output)?;
    file.set_permissions(fs::Permissions::from_mode(0o644))?;
    file.sync_all()?;
    File::open(root)?.sync_all()
}

async fn prepare(stage: &Path, previous: &Path, web: &Path, site: &Path) -> io::Result<()> {
    verify_manifest(stage, STAGE_FILES)?;
    verify_catalog(stage)?;
    verify_manifest(previous, WEB_FILES)?;
    require(symlink_target(site)? == previous)?;
    command(
        &[
            "cmp",
            previous.join(SERVICE).to_str().ok_or_else(invalid)?,
            Path::new("/etc/systemd/system")
                .join(SERVICE)
                .to_str()
                .ok_or_else(invalid)?,
        ],
        10,
    )
    .await?;
    if web.exists() {
        verify(stage, previous, web, site, false).await?;
        return Ok(());
    }
    fs::create_dir(web)?;
    fs::set_permissions(web, fs::Permissions::from_mode(0o755))?;
    copy_file(
        &previous.join("clusterpilot-web"),
        &web.join("clusterpilot-web"),
        0o755,
    )?;
    copy_file(&previous.join(SERVICE), &web.join(SERVICE), 0o644)?;
    fs::create_dir(web.join("public"))?;
    fs::set_permissions(web.join("public"), fs::Permissions::from_mode(0o755))?;
    fs::create_dir(web.join("public/static"))?;
    fs::set_permissions(web.join("public/static"), fs::Permissions::from_mode(0o755))?;
    for name in PUBLIC_FILES {
        copy_file(
            &stage.join("public").join(name),
            &web.join("public").join(name),
            0o644,
        )?;
    }
    write_manifest(web, WEB_FILES)?;
    verify_manifest(web, WEB_FILES)
}

async fn arm(stage: &Path) -> io::Result<()> {
    command(
        &[
            "systemd-run",
            "--quiet",
            "--collect",
            "--on-active=12m",
            "--timer-property=AccuracySec=1s",
            &format!("--unit={TIMER}"),
            stage
                .join("clusterpilot-web-maintenance")
                .to_str()
                .ok_or_else(invalid)?,
            "rollback",
        ],
        20,
    )
    .await?;
    command(&["systemctl", "is-active", &format!("{TIMER}.timer")], 10).await?;
    Ok(())
}

async fn disarm() -> io::Result<()> {
    command(&["systemctl", "is-active", &format!("{TIMER}.timer")], 10).await?;
    command(&["systemctl", "stop", &format!("{TIMER}.timer")], 10).await?;
    Ok(())
}

async fn rollback(previous: &Path, web: &Path, site: &Path) -> io::Result<()> {
    verify_manifest(previous, WEB_FILES)?;
    if site.symlink_metadata().is_ok() {
        let target = symlink_target(site)?;
        require(target == previous || target == web)?;
        if target == web {
            switch(site, previous).await?;
            let output = command(
                &["systemctl", "show", "-p", "MainPID", "--value", SERVICE],
                10,
            )
            .await?;
            let pid = std::str::from_utf8(&output)
                .map_err(|_| invalid())?
                .trim()
                .parse::<u32>()
                .map_err(|_| invalid())?;
            require(
                pid > 1
                    && fs::canonicalize(format!("/proc/{pid}/exe"))?
                        == previous.join("clusterpilot-web"),
            )?;
        }
    } else {
        return Err(invalid());
    }
    let _ = command(&["systemctl", "stop", &format!("{TIMER}.timer")], 10).await;
    Ok(())
}

pub async fn run(args: &[String]) -> io::Result<()> {
    if args.len() != 1 || !rustix::process::geteuid().is_root() {
        return Err(invalid());
    }
    let (stage, previous, web, site) = runtime_paths();
    require(std::env::current_exe()?.parent() == Some(stage.as_path()))?;
    trusted_dir(Path::new(RELEASES))?;
    trusted_dir(&stage)?;
    let action = args[0].as_str();
    match action {
        "prepare" => prepare(&stage, &previous, &web, &site).await?,
        "activate" => {
            prepare(&stage, &previous, &web, &site).await?;
            arm(&stage).await?;
            if let Err(error) = switch(&site, &web).await {
                let _ = rollback(&previous, &web, &site).await;
                return Err(error);
            }
            if let Err(error) = verify(&stage, &previous, &web, &site, true).await {
                let _ = rollback(&previous, &web, &site).await;
                return Err(error);
            }
        }
        "confirm" => {
            verify(&stage, &previous, &web, &site, true).await?;
            disarm().await?;
        }
        "verify" => verify(&stage, &previous, &web, &site, true).await?,
        "rollback" => rollback(&previous, &web, &site).await?,
        _ => return Err(invalid()),
    }
    println!("web release {action} OK");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_units_replace_only_the_release_placeholder() {
        let source = b"ExecStart=@BASE@/clusterpilot-publication\n";
        assert_eq!(
            embedded_unit(source, "/opt/release"),
            b"ExecStart=/opt/release/clusterpilot-publication\n"
        );
    }

    #[test]
    fn stage_allowlist_contains_only_the_current_static_release_files() {
        assert!(STAGE_FILES.contains(&"clusterpilot-web-maintenance"));
        assert!(!STAGE_FILES.iter().any(|name| name.ends_with(".py")));
        assert_eq!(PUBLIC_FILES.len(), 4);
    }

    #[test]
    fn rust_release_uses_a_new_versioned_path_and_preserves_web11() {
        assert_eq!(STAGE_NAME, "20261216-r12-globe2");
        assert_eq!(PREVIOUS_NAME, "20261214-web11-globe1");
        assert_eq!(WEB_NAME, "20261216-web12-globe2");
        assert_eq!(TIMER, "clusterpilot-protect-web12-globe2");
    }

    #[test]
    fn checksum_format_rejects_duplicate_and_unlisted_paths() {
        let digest = "a".repeat(64);
        let valid = format!("{digest}  exit-catalog.json\n");
        let entries = parse_manifest(&valid, &["exit-catalog.json"]).unwrap();
        assert_eq!(entries["exit-catalog.json"], digest);
        let duplicate = format!("{valid}{valid}");
        assert!(parse_manifest(&duplicate, &["exit-catalog.json"]).is_err());
        assert!(parse_manifest(&valid, &["clusterpilot-web"]).is_err());
        let unlisted = format!("{digest}  release.py\n");
        assert!(parse_manifest(&unlisted, &["exit-catalog.json"]).is_err());
    }

    #[test]
    fn catalog_requires_the_current_complete_inventory() {
        let catalog = include_bytes!("../../deploy/peer/exit-catalog.json");
        assert!(validate_catalog(catalog).is_ok());
        let old = std::str::from_utf8(catalog)
            .unwrap()
            .replace("\"generation\":2", "\"generation\":1");
        assert!(validate_catalog(old.as_bytes()).is_err());
    }
}
