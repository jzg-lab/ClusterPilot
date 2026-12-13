"""Install the independent, *foreign* EasyTier relay on the designated Linux host.

The only cluster-specific inputs are a literal relay allowlist (one name) and
the four approved source IPs. No member database, network secret or app identity
is accepted. The local, unrelated relay identity never leaves this host.
"""

import argparse
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import sys
import time

from release import BASE, SYSTEM, arm, check, cmd, disarm, put

PORT, RPC = 21776, 21777
UNIT = "clusterpilot-relay.service"
NAME = "standby-relay"
RULE = "cp_standby_d"
SERVICE = SYSTEM / UNIT
ENV = BASE / "local.env"
LIMIT = BASE / "limits.nft"
RELEASE = Path("/opt/clusterpilot-relay")
DIGESTS = {
    "easytier-core": "35b854e0c5853c02733870488c977200f6aa06d09c08d5dc7f9f9e150e7be8d5",
    "easytier-cli": "8da66644ec50dcf618fccf76780991f52dfbe2939797abc0efe0ef4d4c4d3383",
}


def validate(payload):
    check(set(payload) == {"network", "origins", "local"}, "unexpected relay fields")
    network, origins, local = payload["network"], payload["origins"], payload["local"]
    check(re.fullmatch(r"[A-Za-z0-9_.-]{1,100}", network) is not None, "need a literal network name")
    check(set(origins) == {"A", "B", "C", "Mac"}, "unexpected membership")
    for address in [*origins.values(), local]:
        check(
            isinstance(address, str) and ipaddress.IPv4Address(address).is_global,
            "expected a verified single public IPv4",
        )
    servers = {origins[k] for k in ("A", "B", "C")}
    check(len(servers) == 3 and local not in origins.values(), "review shared server address")
    # A roaming Mac can use a server as its current egress. Count it only once.
    return network, sorted(set(origins.values())), local


def filter_text(ips):
    # A single new table. No flushing, NAT, policy changes, or general accept rules.
    return f"""table inet {RULE} {{
 chain input {{
  type filter hook input priority -25; policy accept;
  tcp dport {PORT} ip saddr != {{ {", ".join(ips)} }} drop
  tcp dport {PORT} meta nfproto ipv6 drop
  iifname != "lo" tcp dport {RPC} drop
 }}
 chain output {{
  type filter hook output priority -25; policy accept;
  oifname "lo" tcp dport {RPC} meta skuid != 0 drop
 }}
}}
""".encode()


def unit(ips):
    return f"""[Unit]
Description=ClusterPilot standby transport (no cluster membership)
After=network-online.target nftables.service
Wants=network-online.target
StartLimitIntervalSec=90
StartLimitBurst=4

[Service]
DynamicUser=yes
RuntimeDirectory=clusterpilot-relay
RuntimeDirectoryMode=0700
WorkingDirectory=/run/clusterpilot-relay
UMask=0077
EnvironmentFile={ENV}
ExecStartPre=+/usr/sbin/nft -f {LIMIT}
ExecStart={BASE}/easytier-core --instance-name cp-transport-d --hostname CP-D --no-tun --secure-mode true --private-mode false --listeners tcp://${{RELAY_LOCAL}}:{PORT} --relay-network-whitelist ${{RELAY_NETWORK}} --foreign-relay-bps-limit 1048576 --instance-recv-bps-limit 2097152 --disable-relay-kcp --disable-upnp --disable-p2p --disable-udp-hole-punching --disable-tcp-hole-punching --disable-ipv6 --disable-quic-input --disable-kcp-input --stun-servers --stun-servers-v6 --accept-dns false --rpc-portal 127.0.0.1:{RPC} --console-log-level error
ExecStopPost=+/usr/sbin/nft delete table inet {RULE}
Restart=on-failure
RestartSec=8
TimeoutStopSec=12
StandardOutput=null
MemoryMax=160M
TasksMax=64
CPUQuota=50%
NoNewPrivileges=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectSystem=strict
ProtectHome=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectKernelLogs=yes
ProtectControlGroups=yes
LockPersonality=yes
CapabilityBoundingSet=
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX AF_NETLINK
IPAddressDeny=any
IPAddressAllow=127.0.0.1 {" ".join(ips)}

[Install]
WantedBy=multi-user.target
""".encode()


def verify_path():
    check(
        os.getuid() == 0
        and BASE == RELEASE
        and BASE.stat().st_uid == 0
        and BASE.stat().st_mode & 0o022 == 0,
        "unexpected release or owner",
    )
    for name, digest in DIGESTS.items():
        path = BASE / name
        check(
            not path.is_symlink()
            and path.stat().st_uid == 0
            and path.stat().st_mode & 0o022 == 0
            and hashlib.sha256(path.read_bytes()).hexdigest() == digest,
            "review official binary",
        )


def table_exists():
    tables = subprocess.check_output(["nft", "list", "tables"], text=True).splitlines()
    return f"table inet {RULE}" in tables


def prepare(payload):
    network, ips, local = validate(payload)
    for f in (ENV, LIMIT, BASE / UNIT, SERVICE):
        check(not f.exists() and not f.is_symlink(), "review prior installation")
    check(not table_exists(), "table already exists")
    remote, _, current, _ = os.environ["SSH_CONNECTION"].split()
    check(current == local and remote == payload["origins"]["Mac"], "management path changed")
    for addr, port in [(local, PORT), ("127.0.0.1", RPC)]:
        with socket.socket() as test:
            test.bind((addr, port))
    put(LIMIT, filter_text(ips), 0o600)
    cmd("nft", "-c", "-f", str(LIMIT))
    name = "cp-transit-" + secrets.token_hex(14)
    check(name != network, "unexpected name overlap")
    data = f"ET_NETWORK_NAME={name}\nET_NETWORK_SECRET={secrets.token_hex(32)}\nRELAY_NETWORK={network}\nRELAY_LOCAL={local}\n"
    put(ENV, data.encode(), 0o600)
    put(BASE / UNIT, unit(ips))
    cmd("systemd-analyze", "verify", str(BASE / UNIT))
    print("relay prepared", len(ips), "origins")


def cli(*args):
    return json.loads(
        subprocess.check_output(
            [str(BASE / "easytier-cli"), "-p", f"127.0.0.1:{RPC}", "-o", "json", *args],
            timeout=6,
            stderr=subprocess.DEVNULL,
        )
    )


def verify():
    check(
        SERVICE.is_file()
        and not SERVICE.is_symlink()
        and SERVICE.read_bytes() == (BASE / UNIT).read_bytes(),
        "unit changed",
    )
    cmd("systemctl", "is-active", UNIT)
    check(table_exists(), "missing relay filter")
    info = cli("node")
    check(not info.get("ipv4_addr") and not info.get("proxy_cidrs"), "unexpected network interface")
    check(not cli("credential", "list")["credentials"], "unexpected enrollment")
    check(not cli("connector", "list"), "unexpected outgoing connection")
    check(len(cli("peer")) == 1, "unexpected local network peers")
    print("local checks passed, no member authority or private host route")


def rollback():
    if SERVICE.exists():
        check(
            not SERVICE.is_symlink() and SERVICE.read_bytes() == (BASE / UNIT).read_bytes(),
            "different unit",
        )
        cmd("systemctl", "disable", "--now", UNIT)
        check(not table_exists(), "inspect relay filter after stop")
        SERVICE.unlink()
        cmd("systemctl", "daemon-reload")
        print("relay stopped, original network untouched")


def activate():
    check(not SERVICE.exists() and not SERVICE.is_symlink() and not table_exists(), "installation exists")
    arm(NAME, Path(__file__).resolve())
    try:
        put(SERVICE, (BASE / UNIT).read_bytes())
        cmd("systemctl", "daemon-reload")
        cmd("systemctl", "start", UNIT)
        time.sleep(3)
        verify()
    except Exception:
        rollback()
        raise


def main():
    p = argparse.ArgumentParser()
    p.add_argument("action", choices=("prepare", "activate", "verify", "confirm", "rollback"))
    args = p.parse_args()
    verify_path()
    if args.action == "prepare":
        prepare(json.load(sys.stdin))
    elif args.action == "activate":
        activate()
    elif args.action == "rollback":
        rollback()
    else:
        verify()
        if args.action == "confirm":
            cmd("systemctl", "enable", UNIT)
            disarm(NAME)


if __name__ == "__main__":
    main()
