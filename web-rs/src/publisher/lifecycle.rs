use super::*;
use std::{fs::File, os::unix::fs::MetadataExt, process::Stdio};
use tokio::{process::Command, time::sleep};

const LABEL: &str = "org.clusterpilot.publisher";

fn paths() -> io::Result<(PathBuf, PathBuf, String)> {
    let home = std::env::home_dir().ok_or_else(bad)?;
    let uid = rustix::process::getuid().as_raw();
    Ok((
        home.join("Library/Application Support/ClusterPilotNode/publisher"),
        home.join("Library/LaunchAgents/org.clusterpilot.publisher.plist"),
        format!("gui/{uid}"),
    ))
}

async fn check_installation(dir: &Path) -> io::Result<()> {
    let meta = dir.symlink_metadata()?;
    if !dir.is_absolute()
        || !meta.is_dir()
        || meta.uid() != rustix::process::getuid().as_raw()
        || meta.mode() & 0o777 != 0o700
        || dir.canonicalize()? != dir
        || std::env::current_exe()? != dir.join("clusterpilot-publisher")
    {
        return Err(bad());
    }
    command(&["shasum", "-a", "256", "-c", "SHA256SUMS"], dir).await?;
    command(
        &["codesign", "--verify", "--strict", "clusterpilot-publisher"],
        dir,
    )
    .await?;
    Ok(())
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn launch_agent(dir: &Path) -> io::Result<Vec<u8>> {
    let binary = escape_xml(
        dir.join("clusterpilot-publisher")
            .to_str()
            .ok_or_else(bad)?,
    );
    let working = escape_xml(dir.to_str().ok_or_else(bad)?);
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>{LABEL}</string><key>WorkingDirectory</key><string>{working}</string><key>ProgramArguments</key><array><string>{binary}</string><string>serve</string></array><key>RunAtLoad</key><true/><key>KeepAlive</key><true/><key>ThrottleInterval</key><integer>20</integer><key>ProcessType</key><string>Background</string><key>AbandonProcessGroup</key><false/><key>ExitTimeOut</key><integer>12</integer><key>StandardOutPath</key><string>/dev/null</string><key>StandardErrorPath</key><string>/dev/null</string></dict></plist>\n"
    )
    .into_bytes())
}

async fn command(args: &[&str], cwd: &Path) -> io::Result<Vec<u8>> {
    let Some((program, rest)) = args.split_first() else {
        return Err(bad());
    };
    let output = timeout(Duration::from_secs(25), async {
        Command::new(program)
            .args(rest)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", std::env::home_dir().ok_or_else(bad)?)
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

fn save_plist(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    use std::io::Write;
    file.write_all(bytes)?;
    file.sync_all()?;
    if let Some(parent) = path.parent() {
        File::open(parent)?.sync_all()?;
    }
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

fn verify_launch_agents(path: &Path) -> io::Result<()> {
    let parent = path.parent().ok_or_else(bad)?;
    let meta = parent.symlink_metadata()?;
    if !meta.is_dir()
        || meta.file_type().is_symlink()
        || meta.uid() != rustix::process::getuid().as_raw()
        || meta.mode() & 0o022 != 0
    {
        return Err(bad());
    }
    Ok(())
}

async fn installed_status(dir: &Path, domain: &str) -> io::Result<String> {
    command(&["launchctl", "print", &format!("{domain}/{LABEL}")], dir).await?;
    let identity = existing_identity()?;
    inspect(dir, &identity)
}

pub(super) async fn run(action: &str) -> io::Result<()> {
    if rustix::process::geteuid().is_root() || !cfg!(target_os = "macos") {
        return Err(bad());
    }
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    let (dir, plist, domain) = paths()?;
    if std::env::current_exe()? != dir.join("clusterpilot-publisher") {
        return Err(bad());
    }
    match action {
        "prepare" => {
            check_installation(&dir).await?;
            verify_launch_agents(&plist)?;
            let _lock = publisher_lock(&dir)?;
            if plist.symlink_metadata().is_ok()
                || dir.join("decision.json").symlink_metadata().is_ok()
            {
                return Err(bad());
            }
            self_test()?;
            let identity = create_identity()?;
            save_plist(&plist, &launch_agent(&dir)?)?;
            println!("publisher prepared, not activated ({})", identity.id);
            Ok(())
        }
        "public" => {
            check_installation(&dir).await?;
            verify_launch_agents(&plist)?;
            verify_plist(&plist, &launch_agent(&dir)?)?;
            println!("{}", existing_identity()?.code);
            Ok(())
        }
        "import" => {
            check_installation(&dir).await?;
            verify_launch_agents(&plist)?;
            verify_plist(&plist, &launch_agent(&dir)?)?;
            let _lock = publisher_lock(&dir)?;
            existing_identity()?.import(&dir)?;
            println!("publisher assignment accepted");
            Ok(())
        }
        "activate" => {
            check_installation(&dir).await?;
            verify_launch_agents(&plist)?;
            verify_plist(&plist, &launch_agent(&dir)?)?;
            command(
                &[
                    "launchctl",
                    "bootstrap",
                    &domain,
                    plist.to_str().ok_or_else(bad)?,
                ],
                &dir,
            )
            .await?;
            for _ in 0..35 {
                if let Ok(status) = installed_status(&dir, &domain).await
                    && (status.contains(" state running") || status.contains(" state stopped"))
                {
                    println!("{status}");
                    return Ok(());
                }
                sleep(Duration::from_secs(1)).await;
            }
            Err(bad())
        }
        "verify" => {
            check_installation(&dir).await?;
            verify_launch_agents(&plist)?;
            verify_plist(&plist, &launch_agent(&dir)?)?;
            println!("{}", installed_status(&dir, &domain).await?);
            Ok(())
        }
        "rollback" => {
            check_installation(&dir).await?;
            verify_launch_agents(&plist)?;
            verify_plist(&plist, &launch_agent(&dir)?)?;
            command(
                &["launchctl", "bootout", &format!("{domain}/{LABEL}")],
                &dir,
            )
            .await?;
            println!("publisher unloaded, keychain and decision retained");
            Ok(())
        }
        _ => Err(bad()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_agent_escapes_paths_and_keeps_the_narrow_user_service() {
        let dir = Path::new("/Users/owner/Library/Application Support/Cluster & Pilot/<Mac>");
        let plist = String::from_utf8(launch_agent(dir).unwrap()).unwrap();
        assert!(plist.contains("<string>/Users/owner/Library/Application Support/Cluster &amp; Pilot/&lt;Mac&gt;/clusterpilot-publisher</string>"));
        assert!(plist.contains("<string>serve</string>"));
        assert!(plist.contains("<key>KeepAlive</key><true/>"));
        assert!(plist.contains("<key>RunAtLoad</key><true/>"));
        assert!(!plist.contains("/Library/LaunchDaemons"));
    }

    #[test]
    fn launch_agent_record_is_exclusive_private_and_exact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("publisher.plist");
        let content = b"private service definition";
        save_plist(&path, content).unwrap();
        verify_plist(&path, content).unwrap();
        assert!(save_plist(&path, b"replacement").is_err());
        assert!(verify_plist(&path, b"changed").is_err());
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(dir.path().join("target"), &path).unwrap();
        assert!(verify_plist(&path, content).is_err());
    }
}
