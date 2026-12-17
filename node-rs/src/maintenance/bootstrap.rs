//! Administrator-only generation of one digest-bound enrollment. Never
//! called by the public web server or the management agent.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::GzEncoder};
use std::net::Ipv4Addr;
use tar::Builder;
const MESH: &str = include_str!("../../../deploy/bootstrap/clusterpilot-member-mesh.service");
const NODE: &str = include_str!("../../../deploy/bootstrap/clusterpilot-member-node.service");
fn group() -> io::Result<u32> {
    let text = fs::read_to_string("/etc/group")?;
    let mut groups = text
        .lines()
        .filter_map(|l| l.strip_prefix("cp-executor:"))
        .filter_map(|l| l.split(':').nth(1));
    let gid = groups
        .next()
        .ok_or_else(invalid)?
        .parse::<u32>()
        .map_err(|_| invalid())?;
    check(groups.next().is_none() && gid != 0)?;
    Ok(gid)
}
fn options(args: &[String]) -> io::Result<BTreeMap<&str, &str>> {
    let mut opts = BTreeMap::new();
    check(args.len() == 20)?;
    for pair in args.as_chunks::<2>().0 {
        check(
            pair[0].starts_with("--")
                && !pair[1].is_empty()
                && opts.insert(&pair[0][2..], pair[1].as_str()).is_none(),
        )?
    }
    for key in [
        "directory",
        "bin-dir",
        "public-ip",
        "name",
        "private-ip",
        "controller-ip",
        "controller-public-ip",
        "peer-ip",
        "network",
        "ssh-host-key",
    ] {
        check(opts.contains_key(key))?
    }
    Ok(opts)
}
fn forced_command(digest: &str, ip: &str) -> String {
    format!(
        r#"case "$SSH_ORIGINAL_COMMAND" in hostname) exec /bin/hostname;; clusterpilot-install) set -eu; umask 077; d=$(mktemp -d /opt/.clusterpilot-bootstrap.XXXXXXXXXX); trap 'rm -rf -- "$d"' EXIT; cd "$d"; cat >bundle; echo '{digest}  bundle' | sha256sum -c --status; mkdir node; tar -xzf bundle -C node --no-same-owner --no-same-permissions; node/clusterpilot-bootstrap-install {digest} {ip};; *) exit 126;; esac"#
    )
}
fn ipv4(v: &str) -> io::Result<Ipv4Addr> {
    v.parse().map_err(|_| invalid())
}
fn subnet(address: &str, controller: Ipv4Addr) -> io::Result<(Ipv4Addr, String)> {
    let (addr, mask) = address.split_once('/').ok_or_else(invalid)?;
    let ip = ipv4(addr)?;
    let prefix = mask.parse::<u8>().map_err(|_| invalid())?;
    check(
        ip.is_private()
            && controller.is_private()
            && ip != controller
            && (1..=31).contains(&prefix),
    )?;
    let mask = u32::MAX << (32 - prefix);
    let network = u32::from(ip) & mask;
    check(u32::from(controller) & mask == network && address == format!("{ip}/{prefix}"))?;
    Ok((ip, format!("{}/{prefix}", Ipv4Addr::from(network))))
}
fn pack(dir: &Path, target: &Path) -> io::Result<String> {
    let mut names = fs::read_dir(dir)?
        .map(|e| e.map(|v| v.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    let mut bundle = Builder::new(GzEncoder::new(
        File::create_new(target)?,
        Compression::default(),
    ));
    for name in names {
        bundle.append_path_with_name(dir.join(&name), &name)?
    }
    let mut f = bundle.into_inner()?.finish()?;
    f.flush()?;
    f.sync_all()?;
    Ok(sha(&read(target, 256 << 20)?))
}
pub async fn prepare(args: &[String]) -> io::Result<()> {
    if args == ["--help"] {
        println!(
            "clusterpilot-prepare --directory PATH --bin-dir PATH --public-ip IPV4 --name HOST --private-ip CIDR --controller-ip IPV4 --controller-public-ip IPV4 --peer-ip IPV4 --network NAME --ssh-host-key PATH\nRead the EasyTier device credential from standard input. The binary clusterpilot-bootstrap-install must be beside this program or in --bin-dir."
        );
        return Ok(());
    }
    restrict();
    check(root())?;
    let o = options(args)?;
    let name = o["name"];
    let network = o["network"];
    check(
        crate::network::endpoint::hostname(name)
            && name == name.to_ascii_lowercase()
            && crate::state_io::id(network),
    )?;
    let dest = Path::new(o["directory"]);
    let bins = Path::new(o["bin-dir"]);
    let parent = dest.parent().ok_or_else(invalid)?;
    check(
        dest.is_absolute()
            && parent.canonicalize()? == parent
            && bins.is_absolute()
            && matches!(dest.symlink_metadata(),Err(e)if e.kind()==io::ErrorKind::NotFound),
    )?;
    let target_name = dest
        .file_name()
        .and_then(|v| v.to_str())
        .filter(|s| valid_id(s))
        .ok_or_else(invalid)?;
    let controller = ipv4(o["controller-ip"])?;
    let public = ipv4(o["public-ip"])?;
    let source = ipv4(o["controller-public-ip"])?;
    let peer = ipv4(o["peer-ip"])?;
    let (ip, cidr) = subnet(o["private-ip"], controller)?;
    let host =
        String::from_utf8(read(Path::new(o["ssh-host-key"]), 8192)?).map_err(|_| invalid())?;
    let mut values = host.split_whitespace();
    check(values.next() == Some("ssh-ed25519"))?;
    let key = values.next().ok_or_else(invalid)?;
    let raw = STANDARD.decode(key).map_err(|_| invalid())?;
    check(raw.len() == 51 && raw.starts_with(b"\0\0\0\x0bssh-ed25519\0\0\0\x20"))?;
    let mut credential = String::new();
    io::stdin().take(128).read_to_string(&mut credential)?;
    let credential = credential.trim();
    crate::state_io::key(credential).map_err(|_| invalid())?;
    let gid = group()?;
    let staging = tempfile::tempdir_in(parent)?;
    let dir = staging.path().join("node");
    let target = staging.path().join("target");
    fs::create_dir(&dir)?;
    fs::create_dir(&target)?;
    for (name, data) in [
        ("clusterpilot-member-node.service", NODE),
        ("clusterpilot-member-mesh.service", MESH),
    ] {
        fs::write(dir.join(name), data)?
    }
    let companion = std::env::current_exe()?.with_file_name("clusterpilot-bootstrap-install");
    let bootstrap_installer = if companion.is_file() {
        companion
    } else {
        bins.join("clusterpilot-bootstrap-install")
    };
    for name in ["clusterpilot-node", "easytier-core"] {
        let src = bins.join(name);
        let meta = src.symlink_metadata()?;
        check(
            meta.is_file()
                && !meta.file_type().is_symlink()
                && meta.uid() == 0
                && meta.mode() & 0o022 == 0
                && meta.mode() & 0o111 != 0
                && meta.len() > 0
                && meta.len() <= 256 << 20,
        )?;
        fs::copy(src, dir.join(name))?;
    }
    let installer = bootstrap_installer;
    let meta = installer.symlink_metadata()?;
    check(
        meta.is_file()
            && !meta.file_type().is_symlink()
            && meta.uid() == 0
            && meta.mode() & 0o022 == 0
            && meta.mode() & 0o111 != 0
            && meta.len() > 0
            && meta.len() <= 256 << 20,
    )?;
    fs::copy(installer, dir.join("clusterpilot-bootstrap-install"))?;
    fs::set_permissions(
        dir.join("clusterpilot-bootstrap-install"),
        fs::Permissions::from_mode(0o755),
    )?;
    let private = o["private-ip"];
    let mesh = format!(
        "instance_name = \"clusterpilot\"\nhostname = \"{}\"\nipv4 = \"{private}\"\nlisteners = []\nroutes = [\"{cidr}\"]\nstun_servers = []\nstun_servers_v6 = []\n[network_identity]\nnetwork_name = \"{network}\"\n[[peer]]\nuri = \"tcp://{peer}:11010\"\n",
        name.split('.').next().unwrap()
    );
    fs::write(dir.join("mesh.toml"), mesh)?;
    fs::write(
        dir.join("credential.env"),
        format!("ET_CREDENTIAL={credential}\n"),
    )?;
    let filter = format!(
        include_str!("filter.nft.in"),
        controller = controller,
        ip = ip,
        cidr = cidr
    );
    fs::write(dir.join("filter.nft"), filter)?;
    let cfg = json!({"listen":format!("{ip}:7411"),"audit_file":"/var/lib/clusterpilot-member-node/audit.jsonl","token_file":"/etc/clusterpilot-member/node.token","cert_file":"/etc/clusterpilot-member/tls.pem","key_file":"/etc/clusterpilot-member/tls.key"});
    fs::write(dir.join("settings.json"), serde_json::to_vec(&cfg)?)?;
    fs::write(
        dir.join("node.token"),
        format!("{}\n", hex(&random::<32>().map_err(|_| invalid())?)),
    )?;
    // The node is its own pinned trust anchor. Mark it as a server
    // certificate explicitly, regardless of local OpenSSL defaults.
    run(
        Path::new("openssl"),
        &[
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "365",
            "-subj",
            &format!("/CN={name}"),
            "-addext",
            &format!("subjectAltName=DNS:{name}"),
            "-addext",
            "basicConstraints=critical,CA:FALSE",
            "-addext",
            "extendedKeyUsage=serverAuth",
            "-out",
            as_str(&dir.join("tls.pem"))?,
            "-keyout",
            as_str(&dir.join("tls.key"))?,
        ],
        &[],
        30,
    )
    .await?;
    for name in ["tls.pem", "node.token"] {
        fs::copy(dir.join(name), target.join(name))?;
    }
    let mut entries = fs::read_dir(&dir)?
        .map(|entry| entry.map(|value| value.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    entries.sort();
    let mut sums = String::new();
    for entry in entries {
        let name = entry.to_str().ok_or_else(invalid)?;
        let bytes = read(&dir.join(name), 256 << 20)?;
        sums.push_str(&format!("{}  {name}\n", sha(&bytes)));
    }
    fs::write(dir.join("SHA256SUMS"), sums)?;
    let digest = pack(&dir, &target.join("bundle.tar.gz"))?;
    let command = forced_command(&digest, &ip.to_string());
    run(
        Path::new("ssh-keygen"),
        &[
            "-q",
            "-N",
            "",
            "-t",
            "ed25519",
            "-f",
            as_str(&target.join("identity"))?,
            "-C",
            &format!("clusterpilot-bootstrap-{name}"),
        ],
        &[],
        15,
    )
    .await?;
    let identity = fs::read_to_string(target.join("identity.pub"))?;
    fs::write(
        target.join("authorized_key"),
        format!(
            "restrict,from=\"{source},{controller}\",command={} {identity}",
            json!(command)
        ),
    )?;
    fs::write(
        target.join("known_hosts"),
        format!("clusterpilot-target ssh-ed25519 {key}\n"),
    )?;
    let config = json!({"public_ip":public,"private_name":name,"private_ip":ip,"port":22,"user":"root","identity_file":dest.join("identity"),"known_hosts_file":dest.join("known_hosts"),"bundle_file":dest.join("bundle.tar.gz"),"membership_file":Path::new("/var/lib/clusterpilot-members").join(target_name)});
    fs::write(target.join("target.json"), serde_json::to_vec(&config)?)?;
    for name in ["bundle.tar.gz", "identity", "known_hosts", ""] {
        let file = File::open(target.join(name))?;
        rustix::fs::fchown(&file, None, Some(rustix::process::Gid::from_raw(gid)))?;
        file.set_permissions(fs::Permissions::from_mode(if name.is_empty() {
            0o750
        } else {
            0o440
        }))?;
        file.sync_all()?
    }
    fs::rename(target, dest)?;
    File::open(parent)?.sync_all()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn member_installer_includes_the_rust_install_entry() {
        let command = forced_command(&"a".repeat(64), "10.11.12.4");
        assert!(command.contains("sha256sum -c --status"));
        assert!(command.contains("clusterpilot-bootstrap-install"));
        assert!(command.contains("mktemp -d /opt/.clusterpilot-bootstrap."));
        // Replacing the shell skips its EXIT trap and leaves the private bundle behind.
        assert!(!command.contains("exec node/"));
        assert!(!command.contains("install.sh"));
        assert!(NODE.contains("ExecStart=/opt/clusterpilot-member/clusterpilot-node /etc/"));
        assert_eq!(
            subnet("10.11.12.4/24", ipv4("10.11.12.2").unwrap())
                .unwrap()
                .1,
            "10.11.12.0/24"
        );
        assert!(subnet("10.11.12.4/24", ipv4("10.11.13.2").unwrap()).is_err())
    }
}
