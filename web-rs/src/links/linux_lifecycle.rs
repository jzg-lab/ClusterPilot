//! Local installation and recovery for the Linux links observer.
//!
//! The helper only manages its own unprivileged observer and systemd units. It
//! never reads a manager signing key or edits the EasyTier member grant.
use super::*;
use std::{
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    process::Stdio,
};
use tokio::process::Command;

const BASE: &str = "/opt/clusterpilot-links";
const STANDBY: &str = "/opt/clusterpilot-standby";
const STATE: &str = "/var/lib/clusterpilot-links";
const SERVICE: &str = "clusterpilot-links.service";
const HELPER: &str = "clusterpilot-link-local.service";
const SERVICE_DIR: &str = "/etc/systemd/system";
const BINARY: &str = "/opt/clusterpilot-links/clusterpilot-links";
const CLI: &str = "/opt/clusterpilot-links/easytier-cli";

struct Paths {
    base: PathBuf,
    standby: PathBuf,
    state: PathBuf,
    binary: PathBuf,
    cli: PathBuf,
    service_dir: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleFile {
    role: String,
    primary: std::net::Ipv4Addr,
    relay: std::net::Ipv4Addr,
}

fn role_file(raw: &[u8], role: &str) -> io::Result<RoleFile> {
    let row: RoleFile = serde_json::from_slice(raw).map_err(|_| bad())?;
    if row.role != role
        || row.primary == row.relay
        || !super::routable(row.primary)
        || !super::routable(row.relay)
    {
        return Err(bad());
    }
    Ok(row)
}

impl Paths {
    fn new() -> Self {
        Self {
            base: BASE.into(),
            standby: STANDBY.into(),
            state: STATE.into(),
            binary: BINARY.into(),
            cli: CLI.into(),
            service_dir: SERVICE_DIR.into(),
        }
    }

    async fn verify_package(&self) -> io::Result<()> {
        let base = self.base.symlink_metadata()?;
        let executable = std::env::current_exe()?.canonicalize()?;
        if !base.is_dir()
            || base.file_type().is_symlink()
            || base.uid() != 0
            || base.mode() & 0o022 != 0
            || self.base.canonicalize()? != self.base
            || executable != self.binary
        {
            return Err(bad());
        }
        for (path, mode) in [
            (&self.binary, 0o755),
            (&self.base.join("clusterpilot-links.service"), 0o644),
            (&self.base.join("clusterpilot-link-local.service"), 0o644),
        ] {
            verify_root_file(path, mode)?;
        }
        verify_root_file(&self.base.join("SHA256SUMS"), 0o644)?;
        command(
            Path::new("sha256sum"),
            &["--strict", "--quiet", "-c", "SHA256SUMS"],
            &self.base,
            None,
        )
        .await?;
        Ok(())
    }

    fn endpoints(&self, role: &str) -> io::Result<()> {
        verify_root_dir(&self.standby)?;
        let path = self.standby.join("endpoints.json");
        verify_root_file(&path, 0o600)?;
        let bytes = read(&path, 2048, 0o077)?;
        role_file(&bytes, role)?;
        Ok(())
    }

    fn easytier_source(&self, role: &str) -> PathBuf {
        if role == "C" {
            self.standby.join("easytier-cli")
        } else {
            PathBuf::from("/opt/clusterpilot/bin/easytier-cli")
        }
    }
}

fn verify_root_dir(path: &Path) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir()
        || meta.file_type().is_symlink()
        || meta.uid() != 0
        || meta.mode() & 0o022 != 0
        || path.canonicalize()? != path
    {
        return Err(bad());
    }
    Ok(())
}

fn verify_root_file(path: &Path, mode: u32) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || meta.uid() != 0
        || meta.mode() & 0o777 != mode
        || meta.nlink() != 1
        || path.canonicalize()? != path
    {
        return Err(bad());
    }
    Ok(())
}

fn absent(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

async fn command(
    program: &Path,
    args: &[&str],
    cwd: &Path,
    credentials: Option<&Path>,
) -> io::Result<Vec<u8>> {
    let output = timeout(Duration::from_secs(45), async {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .env("LANG", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Some(dir) = credentials {
            cmd.env("CREDENTIALS_DIRECTORY", dir);
        }
        cmd.output().await
    })
    .await
    .map_err(|_| bad())??;
    if !output.status.success() || output.stdout.len() > 65536 {
        return Err(bad());
    }
    Ok(output.stdout)
}

async fn run_agent(paths: &Paths, args: &[&str]) -> io::Result<Vec<u8>> {
    command(&paths.binary, args, &paths.state, Some(&paths.standby)).await
}

fn install_exclusive(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    File::open(path.parent().ok_or_else(bad)?)?.sync_all()?;
    Ok(())
}

fn service_source(paths: &Paths, name: &str) -> PathBuf {
    paths.base.join(name)
}

fn service_installed(name: &str) -> PathBuf {
    Path::new(SERVICE_DIR).join(name)
}

fn verify_services(paths: &Paths) -> io::Result<()> {
    for name in [SERVICE, HELPER] {
        let original = service_source(paths, name);
        let installed = service_installed(name);
        verify_root_file(&installed, 0o644)?;
        if fs::read(&installed)? != fs::read(&original)? {
            return Err(bad());
        }
    }
    Ok(())
}

async fn verify_active(paths: &Paths) -> io::Result<()> {
    verify_services(paths)?;
    command(
        Path::new("systemctl"),
        &["is-active", SERVICE, HELPER],
        &paths.base,
        None,
    )
    .await?;
    let status = run_agent(paths, &["inspect", paths.cli.to_str().ok_or_else(bad)?]).await?;
    io::stdout().write_all(&status)
}

pub(super) async fn run(role: &str, action: &str) -> io::Result<()> {
    if rustix::process::geteuid().as_raw() != 0 || !matches!(role, "A" | "B" | "C") {
        return Err(bad());
    }
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    let paths = Paths::new();
    paths.verify_package().await?;

    if action == "rollback" {
        verify_services(&paths)?;
        command(
            Path::new("systemctl"),
            &["disable", "--now", SERVICE],
            &paths.base,
            None,
        )
        .await?;
        command(Path::new("systemctl"), &["stop", HELPER], &paths.base, None).await?;
        println!("links observer stopped; network identity retained");
        return Ok(());
    }

    paths.endpoints(role)?;
    if action == "prepare" {
        let unit_dir = paths.service_dir.clone();
        verify_root_dir(&unit_dir)?;
        for path in [
            &paths.cli,
            &service_installed(SERVICE),
            &service_installed(HELPER),
            &paths.state,
            &PathBuf::from("/var/lib/private/clusterpilot-links"),
        ] {
            if !absent(path)? {
                return Err(bad());
            }
        }
        let source = paths.easytier_source(role);
        verify_root_file(&source, 0o755)?;
        let version = command(&source, &["--version"], &paths.base, None).await?;
        if !String::from_utf8_lossy(&version).contains("2.6.4") {
            return Err(bad());
        }
        command(
            Path::new("systemctl"),
            &["is-active", "clusterpilot-standby.service"],
            &paths.base,
            None,
        )
        .await?;
        let bytes = fs::read(&source)?;
        if bytes.len() > 64 << 20 {
            return Err(bad());
        }
        install_exclusive(&paths.cli, &bytes, 0o755)?;
        command(
            Path::new("systemd-run"),
            &[
                "--quiet",
                "--pipe",
                "--wait",
                "--collect",
                "-p",
                "DynamicUser=yes",
                "-p",
                "User=clusterpilot-links",
                "-p",
                "StateDirectory=clusterpilot-links",
                "-p",
                "StateDirectoryMode=0700",
                "-p",
                "WorkingDirectory=/var/lib/clusterpilot-links",
                "-p",
                "UMask=0077",
                BINARY,
                "init",
            ],
            &paths.base,
            None,
        )
        .await?;
        for name in [SERVICE, HELPER] {
            let bytes = fs::read(service_source(&paths, name))?;
            install_exclusive(&service_installed(name), &bytes, 0o644)?;
        }
        command(
            Path::new("systemctl"),
            &["daemon-reload"],
            &paths.base,
            None,
        )
        .await?;
        println!("links observer prepared; activation is a separate step");
        return Ok(());
    }

    verify_services(&paths)?;
    verify_root_file(&paths.cli, 0o755)?;
    let expected = fs::read(paths.easytier_source(role))?;
    if fs::read(&paths.cli)? != expected {
        return Err(bad());
    }
    if action == "public" {
        let public = run_agent(&paths, &["public"]).await?;
        return io::stdout().write_all(&public);
    }
    if action == "activate" {
        command(
            Path::new("systemctl"),
            &["enable", "--now", SERVICE],
            &paths.base,
            None,
        )
        .await?;
    } else if action != "verify" {
        return Err(bad());
    }
    verify_active(&paths).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_select_only_the_enrolled_easy_tier_copy() {
        let paths = Paths::new();
        assert_eq!(
            paths.easytier_source("C"),
            PathBuf::from("/opt/clusterpilot-standby/easytier-cli")
        );
        assert_eq!(
            paths.easytier_source("A"),
            PathBuf::from("/opt/clusterpilot/bin/easytier-cli")
        );
        assert_eq!(
            paths.easytier_source("B"),
            PathBuf::from("/opt/clusterpilot/bin/easytier-cli")
        );
        assert_eq!(
            service_installed(SERVICE),
            PathBuf::from(SERVICE_DIR).join(SERVICE)
        );
    }

    #[test]
    fn missing_paths_are_distinct_from_unreadable_paths() {
        let dir = tempfile::tempdir().unwrap();
        assert!(absent(&dir.path().join("missing")).unwrap());
        let file = dir.path().join("present");
        fs::write(&file, b"x").unwrap();
        assert!(!absent(&file).unwrap());
    }

    #[test]
    fn role_file_accepts_only_the_matching_independent_public_endpoints() {
        let valid = br#"{"role":"A","primary":"8.8.8.8","relay":"1.1.1.1"}"#;
        assert!(role_file(valid, "A").is_ok());
        assert!(role_file(valid, "B").is_err());
        assert!(
            role_file(
                br#"{"role":"A","primary":"8.8.8.8","relay":"8.8.8.8"}"#,
                "A"
            )
            .is_err()
        );
        assert!(
            role_file(
                br#"{"role":"A","primary":"127.0.0.1","relay":"1.1.1.1"}"#,
                "A"
            )
            .is_err()
        );
        assert!(
            role_file(
                br#"{"role":"A","primary":"8.8.8.8","relay":"1.1.1.1","admin":true}"#,
                "A"
            )
            .is_err()
        );
    }
}
