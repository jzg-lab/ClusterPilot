use super::*;
use std::{fs::File, os::unix::fs::MetadataExt, process::Stdio};
use tokio::process::Command;

const LABEL: &str = "org.clusterpilot.links";

struct Paths {
    root: PathBuf,
    base: PathBuf,
    standby: PathBuf,
    binary: PathBuf,
    easytier_cli: PathBuf,
    plist: PathBuf,
    domain: String,
}

impl Paths {
    fn new() -> io::Result<Self> {
        let home = std::env::home_dir().ok_or_else(bad)?;
        let uid = rustix::process::getuid().as_raw();
        let root = home.join("Library/Application Support/ClusterPilotNode");
        let base = root.join("links");
        let standby = root.join("standby");
        Ok(Self {
            binary: base.join("clusterpilot-links"),
            easytier_cli: root.join("easytier-cli"),
            plist: home.join("Library/LaunchAgents/org.clusterpilot.links.plist"),
            domain: format!("gui/{uid}"),
            root,
            base,
            standby,
        })
    }

    fn check_directories(&self) -> io::Result<()> {
        let uid = rustix::process::getuid().as_raw();
        for dir in [&self.root, &self.base, &self.standby] {
            let meta = dir.symlink_metadata()?;
            if !meta.is_dir()
                || meta.file_type().is_symlink()
                || meta.uid() != uid
                || meta.mode() & 0o077 != 0
                || dir.canonicalize()? != *dir
            {
                return Err(bad());
            }
        }
        let cli = self.easytier_cli.symlink_metadata()?;
        if !cli.is_file() || cli.file_type().is_symlink() || cli.uid() != uid {
            return Err(bad());
        }
        let plist_dir = self.plist.parent().ok_or_else(bad)?;
        let meta = plist_dir.symlink_metadata()?;
        if !meta.is_dir()
            || meta.file_type().is_symlink()
            || meta.uid() != uid
            || meta.mode() & 0o022 != 0
        {
            return Err(bad());
        }
        Ok(())
    }

    async fn check_package(&self) -> io::Result<()> {
        self.check_directories()?;
        let executable = std::env::current_exe()?;
        if executable != self.binary || self.base.canonicalize()? != self.base {
            return Err(bad());
        }
        command(
            &["shasum", "-a", "256", "-c", "SHA256SUMS"],
            &self.base,
            &self.standby,
        )
        .await?;
        Ok(())
    }

    fn plist(&self) -> io::Result<Vec<u8>> {
        let binary = xml(self.binary.to_str().ok_or_else(bad)?);
        let working = xml(self.base.to_str().ok_or_else(bad)?);
        let standby = xml(self.standby.to_str().ok_or_else(bad)?);
        Ok(format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>{LABEL}</string><key>WorkingDirectory</key><string>{working}</string><key>ProgramArguments</key><array><string>{binary}</string><string>serve</string><string>{}</string></array><key>EnvironmentVariables</key><dict><key>CREDENTIALS_DIRECTORY</key><string>{standby}</string></dict><key>RunAtLoad</key><true/><key>KeepAlive</key><true/><key>ThrottleInterval</key><integer>30</integer><key>ProcessType</key><string>Background</string><key>StandardOutPath</key><string>/dev/null</string><key>StandardErrorPath</key><string>/dev/null</string></dict></plist>\n",
            xml(self.easytier_cli.to_str().ok_or_else(bad)?)
        )
        .into_bytes())
    }
}

fn xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

async fn command(args: &[&str], cwd: &Path, credentials: &Path) -> io::Result<Vec<u8>> {
    let Some((program, rest)) = args.split_first() else {
        return Err(bad());
    };
    let output = timeout(Duration::from_secs(30), async {
        Command::new(program)
            .args(rest)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", std::env::home_dir().ok_or_else(bad)?)
            .env("CREDENTIALS_DIRECTORY", credentials)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
    })
    .await
    .map_err(|_| bad())??;
    if !output.status.success() || output.stdout.len() > 65536 {
        return Err(bad());
    }
    Ok(output.stdout)
}

async fn run_binary(paths: &Paths, args: &[&str]) -> io::Result<Vec<u8>> {
    let mut command_args = vec![paths.binary.to_str().ok_or_else(bad)?];
    command_args.extend_from_slice(args);
    command(&command_args, &paths.base, &paths.standby).await
}

fn write_plist(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    File::open(path.parent().ok_or_else(bad)?)?.sync_all()?;
    Ok(())
}

fn verify_plist(path: &Path, expected: &[u8]) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || meta.uid() != rustix::process::getuid().as_raw()
        || meta.mode() & 0o777 != 0o600
        || fs::read(path)? != expected
    {
        return Err(bad());
    }
    Ok(())
}

pub(super) async fn run(action: &str) -> io::Result<()> {
    if rustix::process::geteuid().is_root() {
        return Err(bad());
    }
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    let paths = Paths::new()?;
    paths.check_package().await?;
    let plist = paths.plist()?;
    match action {
        "prepare" => {
            if paths.plist.symlink_metadata().is_ok() {
                return Err(bad());
            }
            run_binary(&paths, &["init"]).await?;
            write_plist(&paths.plist, &plist)?;
            println!("link observer prepared, not activated");
            Ok(())
        }
        "register" => {
            verify_plist(&paths.plist, &plist)?;
            std::io::stdout().write_all(&run_binary(&paths, &["public"]).await?)
        }
        "activate" => {
            verify_plist(&paths.plist, &plist)?;
            command(
                &[
                    "launchctl",
                    "bootstrap",
                    &paths.domain,
                    paths.plist.to_str().ok_or_else(bad)?,
                ],
                &paths.base,
                &paths.standby,
            )
            .await?;
            verify_running(&paths).await
        }
        "verify" => {
            verify_plist(&paths.plist, &plist)?;
            verify_running(&paths).await
        }
        "rollback" => {
            verify_plist(&paths.plist, &plist)?;
            command(
                &["launchctl", "bootout", &format!("{}/{LABEL}", paths.domain)],
                &paths.base,
                &paths.standby,
            )
            .await?;
            fs::remove_file(&paths.plist)?;
            File::open(paths.plist.parent().ok_or_else(bad)?)?.sync_all()?;
            println!("link observer unloaded, identity retained");
            Ok(())
        }
        _ => Err(bad()),
    }
}

async fn verify_running(paths: &Paths) -> io::Result<()> {
    command(
        &["launchctl", "print", &format!("{}/{LABEL}", paths.domain)],
        &paths.base,
        &paths.standby,
    )
    .await?;
    let status = run_binary(
        paths,
        &["inspect", paths.easytier_cli.to_str().ok_or_else(bad)?],
    )
    .await?;
    std::io::stdout().write_all(&status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_agent_keeps_credentials_out_of_arguments() {
        let path = Paths {
            root: "/Users/owner/Library/Application Support/ClusterPilotNode".into(),
            base: "/Users/owner/Library/Application Support/ClusterPilotNode/links".into(),
            standby: "/Users/owner/Library/Application Support/ClusterPilotNode/standby".into(),
            binary:
                "/Users/owner/Library/Application Support/ClusterPilotNode/links/clusterpilot-links"
                    .into(),
            easytier_cli: "/Users/owner/Library/Application Support/ClusterPilotNode/easytier-cli"
                .into(),
            plist: "/Users/owner/Library/LaunchAgents/org.clusterpilot.links.plist".into(),
            domain: "gui/501".into(),
        };
        let plist = String::from_utf8(path.plist().unwrap()).unwrap();
        assert!(plist.contains("<key>EnvironmentVariables</key><dict><key>CREDENTIALS_DIRECTORY</key><string>/Users/owner/Library/Application Support/ClusterPilotNode/standby</string></dict>"));
        assert!(plist.contains("<key>ProgramArguments</key><array><string>/Users/owner/Library/Application Support/ClusterPilotNode/links/clusterpilot-links</string><string>serve</string><string>/Users/owner/Library/Application Support/ClusterPilotNode/easytier-cli</string></array>"));
        assert!(!plist.contains("report.seed"));
        assert!(!plist.contains("/Library/LaunchDaemons"));
    }
}
