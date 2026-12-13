"""Provision B's local observer from a pinned service certificate and a separate peer identity."""
from pathlib import Path
import argparse
import hashlib
import hmac
import ipaddress
import json
import re
import secrets
import ssl
import sys
from urllib import request
from release import BASE, SYSTEM, check, cmd, put

UNIT = "clusterpilot-peer.service"
PORT = 7416


def install(ip, host, fingerprint):
    check(ipaddress.IPv4Address(ip).is_private and re.fullmatch("[a-z0-9.-]+", host), "invalid address")
    check((BASE / "caller.token").stat().st_mode & 0o077 == 0, "unsafe credential mode")
    check(not (SYSTEM / UNIT).exists(), "already installed")
    pem = sys.stdin.buffer.read(16384)
    der = ssl.PEM_cert_to_DER_cert(pem.decode("ascii"))
    check(hmac.compare_digest(hashlib.sha256(der).hexdigest(), fingerprint), "certificate changed")
    put(BASE / "peer.pem", ssl.DER_cert_to_PEM_cert(der).encode())
    if not (BASE / "agent.token").exists():
        put(BASE / "agent.token", (secrets.token_hex(32) + "\n").encode(), 0o600)
    cred = "/run/credentials/" + UNIT + "/"
    node = dict(endpoint=f"https://{host}:7411", private_ip=ip, ca_file=str(BASE / "peer.pem"),
                agent_token_files=dict(observer=cred+"service"), location="东京", kind="server")
    config = dict(source="B", listen=f"127.0.0.1:{PORT}", audit_file="/var/lib/clusterpilot-peer/audit.jsonl",
                  agents=dict(observer=dict(token_file=cred+"agent", nodes=["C"], resource_nodes=["C"])),
                  nodes=dict(C=node))
    put(BASE / "source.json", json.dumps(config).encode())
    unit = f"""[Unit]
Description=ClusterPilot B local read-only caller
After=network.target

[Service]
DynamicUser=yes
StateDirectory=clusterpilot-peer
StateDirectoryMode=0700
LoadCredential=agent:{BASE}/agent.token
LoadCredential=service:{BASE}/caller.token
ExecStart={BASE}/clusterpilot controller {BASE}/source.json
UMask=0077
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
NoNewPrivileges=yes
ProtectKernelTunables=yes
ProtectControlGroups=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
CapabilityBoundingSet=
Restart=on-failure
RestartSec=10
[Install]
WantedBy=multi-user.target
"""
    put(SYSTEM / UNIT, unit.encode())
    cmd("systemctl", "daemon-reload")
    cmd("systemctl", "start", UNIT)
    cmd("systemctl", "is-active", UNIT)


def query():
    token = (BASE / "agent.token").read_text().strip()
    client = request.build_opener(request.ProxyHandler({}))

    def get(path):
        req = request.Request(f"http://127.0.0.1:{PORT}/v1/" + path, headers={"Authorization": "Bearer "+token})
        with client.open(req, timeout=12) as response:
            return json.load(response)

    check(get("nodes") == {"agent": "observer", "nodes": ["C"], "resource_nodes": ["C"]}, "unexpected grants")
    for action in ("hostname", "resources"):
        r = get("nodes/C/"+action)
        check(r["node"] == "C" and r[action] and r["sampled_at"], "missing sample")
        print("B observer -> C", action, r["request_id"], r["sampled_at"], flush=True)
    rows = get("candidates?disk_mib=4096")["nodes"]
    check(len(rows) == 1 and rows[0]["request_id"] == r["request_id"], "wrong sample")
    print("4 GiB disk criterion", rows[0]["reason"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=("install", "query"))
    parser.add_argument("--ip")
    parser.add_argument("--host")
    parser.add_argument("--fingerprint")
    args = parser.parse_args()
    if args.action == "install":
        install(args.ip, args.host, args.fingerprint)
    else:
        query()
