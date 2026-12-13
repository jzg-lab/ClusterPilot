"""Attach an approved stock EasyTier shared relay without replacing existing connectors.

Never touch a service identity or the original network file. Linux uses a
separate, ordered oneshot after EasyTier startup. On Mac use a per-user
LaunchAgent, which only checks the selected instance and connector names.
"""

import argparse
from ipaddress import IPv4Address
import json
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import time

from release import check

HERE = Path(__file__).resolve().parent
FILE = HERE / "endpoints.json"
MAC = Path.home() / "Library/Application Support/ClusterPilotNode"
LABEL = "org.clusterpilot.standby"
TARGET = f"gui/{os.getuid()}"
PLIST = Path.home() / ("Library/LaunchAgents/" + LABEL + ".plist")
UNIT = "clusterpilot-standby.service"
SERVICE = Path("/etc/systemd/system") / UNIT
LINUX = Path("/opt/clusterpilot-standby")
RELAY = "PublicServer_CP-D"
PORTS = {"A": 15888, "B": 15888, "C": 17458, "Mac": 17459}
SCRIPT = Path(__file__).resolve()


def endpoint(addr, port):
    ip = IPv4Address(addr)
    check(ip.is_global and not ip.is_multicast, "expected authorized single IPv4")
    return f"tcp://{ip}:{port}"


def expected(role, data):
    check(set(data) == {"role", "primary", "relay"} and data["role"] == role, "wrong arguments")
    primary = endpoint(data["primary"], 11010)
    standby = endpoint(data["relay"], 21776)
    check(data["primary"] != data["relay"], "independent host required")
    return set() if role == "B" else {primary}, standby


def cli(role, *args, read=True):
    if role == "Mac":
        path = MAC / "easytier-cli"
    elif role == "C":
        path = HERE / "easytier-cli"
    else:
        path = Path("/opt/clusterpilot/bin/easytier-cli")
    p = subprocess.run(
        [str(path), "-p", f"127.0.0.1:{PORTS[role]}", "-o", "json", *args], timeout=5, capture_output=True
    )
    check(p.returncode == 0, "EasyTier command failed")
    if read:
        return json.loads(p.stdout)


def connections(role):
    data = cli(role, "connector", "list")
    items = {r["url"]["url"]: r["status"] for r in data}
    check(len(items) == len(data), "ambiguous connector state")
    return items


PHYSICAL = {"B": "tcp://127.0.0.1:27461", "D": "tcp://127.0.0.1:27462"}


def native(role, rows):
    if role == "Mac":
        return set(rows) - set(PHYSICAL.values())
    return set(rows)


def report(role, original, standby):
    rows = connections(role)
    check(native(role, rows) in (original, original | {standby}), "unknown connector configuration")
    peers = cli(role, "peer")
    cost = [p.get("cost") for p in peers if p.get("hostname") == RELAY]
    state = {
        "original": len(original),
        "original_up": sum(rows[k] == 0 for k in original),
        "configured": standby in rows,
        "transport_up": rows.get(standby) == 0,
        "relay_seen": cost.count("p2p") == 1,
        "other_peers": len(peers) - len(cost) - 1,
    }
    if role == "Mac":
        state["physical_B"] = rows.get(PHYSICAL["B"]) == 0
        state["physical_D"] = rows.get(PHYSICAL["D"]) == 0
        state["contact_B"] = bool(state["original_up"]) or state["physical_B"]
        state["contact_D"] = state["transport_up"] or state["physical_D"]
    return state


def converge(role, original, standby, remove=False):
    # Never delete or replace an existing primary. On cold boot the primary
    # can still be down. Adding a standby must not wait for it.
    rows = connections(role)
    check(native(role, rows) in (original, original | {standby}), "unknown original connector")
    if (standby in rows) == remove:
        cli(role, "connector", "remove" if remove else "add", standby, read=False)
    wanted = original if remove else original | {standby}
    for _ in range(12):
        if native(role, connections(role)) == wanted:
            return
        time.sleep(0.3)
    raise RuntimeError("connector change not observed")


def service(role):
    mesh = "clusterpilot-member-mesh.service" if role == "C" else "clusterpilot-easytier.service"
    return f"""[Unit]
Description=ClusterPilot independent relay connector
After={mesh}
PartOf={mesh}

[Service]
Type=oneshot
ExecStart=/usr/bin/python3 -B {SCRIPT} {role} ensure
RemainAfterExit=yes
TimeoutStartSec=60
ProtectSystem=strict
ProtectHome=yes
NoNewPrivileges=yes
PrivateTmp=yes
PrivateDevices=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
IPAddressDeny=any
IPAddressAllow=127.0.0.1

[Install]
WantedBy={mesh}
""".encode()


def launch():
    return plistlib.dumps(
        dict(
            Label=LABEL,
            ProgramArguments=["/usr/bin/python3", "-B", str(SCRIPT), "Mac", "ensure"],
            RunAtLoad=True,
            StartInterval=120,
            ProcessType="Background",
            StandardOutPath="/dev/null",
            StandardErrorPath="/dev/null",
        )
    )


def persist(role, remove=False):
    def run(*cmd):
        subprocess.run(cmd, check=True, capture_output=True, timeout=65)

    mac = role == "Mac"
    data, path = (launch(), PLIST) if mac else (service(role), SERVICE)
    if remove:
        if path.exists():
            check(
                not path.is_symlink() and path.read_bytes() == data, "review system startup configuration"
            )
            if mac:
                p = subprocess.run(["launchctl", "print", TARGET + "/" + LABEL], capture_output=True)
                if p.returncode == 0:
                    run("launchctl", "bootout", TARGET + "/" + LABEL)
            else:
                run("systemctl", "disable", "--now", UNIT)
            path.unlink()
            if not mac:
                run("systemctl", "daemon-reload")
        return
    with path.open("xb") as f:
        f.write(data)
        os.fchmod(f.fileno(), 0o600 if mac else 0o644)
    if mac:
        run("launchctl", "bootstrap", TARGET, str(path))
    else:
        run("systemctl", "daemon-reload")
        run("systemctl", "enable", "--now", UNIT)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("role", choices=list(PORTS))
    p.add_argument("action", choices=("prepare", "attach", "ensure", "verify", "confirm", "rollback"))
    opts = p.parse_args()
    role = opts.role
    if role == "Mac":
        check(
            sys.platform == "darwin" and os.getuid() != 0 and HERE == MAC / "standby", "wrong Mac location"
        )
    else:
        check(sys.platform == "linux" and os.geteuid() == 0 and HERE == LINUX, "wrong Linux location")
    check(
        HERE.stat().st_uid == os.getuid() and not HERE.stat().st_mode & 0o077, "private directory required"
    )
    if opts.action == "prepare":
        data = json.load(sys.stdin)
        original, standby = expected(role, data)
        check(set(connections(role)) == original, "review baseline")
        check(not (PLIST if role == "Mac" else SERVICE).exists(), "startup unit already exists")
        with FILE.open("x") as f:
            os.fchmod(f.fileno(), 0o600)
            json.dump(data, f)
        print("connector prepared", role)
        return
    check(
        not FILE.is_symlink() and FILE.stat().st_uid == os.getuid() and not FILE.stat().st_mode & 0o077,
        "review endpoint file",
    )
    original, standby = expected(role, json.loads(FILE.read_bytes()))
    if opts.action == "ensure":
        # A single boot-time retry budget, no changes to membership or routing policy.
        for i in range(12):
            try:
                converge(role, original, standby)
                return
            except (RuntimeError, OSError, subprocess.TimeoutExpired):
                if i == 11:
                    raise
                time.sleep(1)
    if opts.action == "attach":
        converge(role, original, standby)
    if opts.action == "rollback":
        persist(role, remove=True)
        converge(role, original, standby, remove=True)
    state = report(role, original, standby)
    print(role, json.dumps(state))
    if opts.action == "confirm":
        check(
            state["transport_up"] and state["relay_seen"] and state["original_up"] == len(original),
            "validate original and standby first",
        )
        persist(role)


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as exc:
        raise SystemExit("standby command failed: " + type(exc).__name__) from None
