"""Package a fixed node enrollment on A. Run as the administrator."""
import argparse
import base64
import grp
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import sys
import tarfile
import tempfile

def main():
    p = argparse.ArgumentParser(description=__doc__)
    for arg in ("directory", "bin-dir", "public-ip", "name", "private-ip", "controller-ip",
                "controller-public-ip", "peer-ip", "network", "ssh-host-key"):
        p.add_argument("--" + arg, required=True)
    args = p.parse_args()
    os.umask(0o077)
    directory = Path(args.directory).resolve()
    private = ipaddress.IPv4Interface(args.private_ip)
    controller = ipaddress.IPv4Address(args.controller_ip)
    public = ipaddress.IPv4Address(args.public_ip)
    peer = ipaddress.IPv4Address(args.peer_ip)
    source = ipaddress.IPv4Address(args.controller_public_ip)
    name = args.name
    if not all(re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", s) for s in name.split(".")):
        p.error("invalid private name")
    if controller not in private.network or controller == private.ip:
        p.error("invalid controller address")
    key = Path(args.ssh_host_key).read_text().split()
    if len(key) < 2 or key[0] != "ssh-ed25519":
        p.error("verified Ed25519 public key required")
    credential = sys.stdin.readline().strip()
    if len(base64.b64decode(credential, validate=True)) != 32:
        p.error("device credential required on stdin")
    targets_group = grp.getgrnam("cp-executor").gr_gid
    if directory.exists():
        p.error("target directory already exists")
    with tempfile.TemporaryDirectory(dir=directory.parent) as staging:
        root = Path(staging)
        target = root / "target"
        target.mkdir()
        assets = root / "node"
        assets.mkdir()
        for filename in ("install.sh", "clusterpilot-member-mesh.service", "clusterpilot-member-node.service"):
            shutil.copyfile(Path(__file__).parent / filename, assets / filename)
        for filename in ("clusterpilot", "easytier-core"):
            shutil.copyfile(Path(args.bin_dir) / filename, assets / filename)
        (assets / "mesh.toml").write_text(f"""instance_name = "clusterpilot"
hostname = {json.dumps(name.split('.')[0])}
ipv4 = "{private}"
listeners = []
routes = ["{private.network}"]
stun_servers = []
stun_servers_v6 = []
[network_identity]
network_name = {json.dumps(args.network)}
[[peer]]
uri = "tcp://{peer}:11010"
""")
        # EasyTier selects device-credential authentication through ET_CREDENTIAL.
        (assets / "credential.env").write_text("ET_CREDENTIAL="+credential+"\n")
        (assets / "filter.nft").write_text(f"""table inet clusterpilot_member {{}}
flush table inet clusterpilot_member
table inet clusterpilot_member {{
 chain input {{
  type filter hook input priority -5; policy accept;
  iifname "cp-et0" ip saddr {controller} ip daddr {private.ip} tcp dport {{ 22, 7411 }} accept
  iifname "cp-et0" ip saddr {controller} ip daddr {private.ip} ip protocol icmp accept
  iifname "cp-et0" ip saddr {private.network} ip daddr {private.ip} meta l4proto tcp ct direction reply ct state established accept
  iifname "cp-et0" drop
  ip daddr {private.ip} tcp dport 7411 drop
 }}
 chain forward {{
  type filter hook forward priority -5; policy accept;
  iifname "cp-et0" drop
  oifname "cp-et0" drop
 }}
 chain output {{
  type filter hook output priority -5; policy accept;
  oifname "lo" ip daddr 127.0.0.1 tcp dport 17458 meta skuid != 0 reject
 }}
}}
""")
        cfg = "/etc/clusterpilot-member/"
        (assets / "settings.json").write_text(json.dumps(dict(listen=f"{private.ip}:7411",
            audit_file="/var/lib/clusterpilot-member-node/audit.jsonl", token_file=cfg+"node.token",
            cert_file=cfg+"tls.pem", key_file=cfg+"tls.key")))
        (assets / "node.token").write_text(secrets.token_hex(32)+"\n")
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "365",
                        "-subj", "/CN="+name, "-addext", "subjectAltName=DNS:"+name,
                        "-out", str(assets/"tls.pem"), "-keyout", str(assets/"tls.key")],
                       check=True, stderr=subprocess.DEVNULL)
        for f in ("tls.pem", "node.token"):
            shutil.copyfile(assets/f, target/f)
        bundle = target/"bundle.tar.gz"
        with tarfile.open(bundle,"w:gz") as archive:
            for item in sorted(assets.iterdir()):
                archive.add(item,arcname=item.name)
        digest = hashlib.sha256(bundle.read_bytes()).hexdigest()
        # Restrict the key on C to the exact bundle approved by the administrator.
        command = ("case \"$SSH_ORIGINAL_COMMAND\" in hostname) exec /bin/hostname;; "
                   "clusterpilot-install) set -eu; umask 077; d=$(mktemp -d); "
                   "trap 'rm -rf -- \"$d\"' EXIT; cd \"$d\"; cat >bundle; "
                   f"echo '{digest}  bundle' | sha256sum -c --status; "
                   f"tar -xzf bundle; /bin/sh install.sh {digest} {private.ip};; *) exit 126;; esac")
        subprocess.run(["ssh-keygen","-q","-N","","-t","ed25519","-f",str(target/"identity"),
                        "-C","clusterpilot-bootstrap-"+name],check=True)
        options = f'restrict,from="{source},{controller}",command='+json.dumps(command)
        (target/"authorized_key").write_text(options+" "+(target/"identity.pub").read_text())
        (target/"known_hosts").write_text("clusterpilot-target "+" ".join(key[:2])+"\n")
        (target/"target.json").write_text(json.dumps(dict(public_ip=str(public),private_name=name,private_ip=str(private.ip),port=22,user="root",
            identity_file=str(directory/"identity"),known_hosts_file=str(directory/"known_hosts"),
            bundle_file=str(directory/"bundle.tar.gz"),membership_file=str(Path("/var/lib/clusterpilot-members")/directory.name))))
        # Only the executor reads the bundle. Both service secrets for the controller
        # are separately installed by its administrator before a query grant.
        for f in (bundle,target/"identity",target/"known_hosts"):
            os.chown(f,0,targets_group)
            f.chmod(0o440)
        os.chown(target,0,targets_group)
        target.chmod(0o750)
        target.rename(directory)

if __name__=="__main__":
    main()
