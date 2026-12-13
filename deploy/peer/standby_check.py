"""A bounded live check on the approved C host only.

A systemd runtime property on the one existing overlay process simulates an
unavailable primary endpoint. No system-wide network filter, reload, credential
change, service restart, or permanent setting. Always verify restoration.
"""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import time

from standby_peer import FILE, RELAY, cli, expected, report
from release import check

MESH = "clusterpilot-member-mesh.service"
APP = "clusterpilot-member-node.service"
NAME = "clusterpilot-end-standby-check"
BASE = Path("/etc/systemd/system") / MESH
TEMP = Path("/run/systemd/system.control") / (MESH + ".d") / "50-IPAddressDeny.conf"


def run(*args):
    return subprocess.run(args, check=True, capture_output=True, timeout=12, text=True).stdout.strip()


def field(unit, key):
    return run("systemctl", "show", unit, "-p", key, "--value")


def policy():
    data = json.loads(FILE.read_bytes())
    primary, other = expected("C", data)
    return data["primary"], primary, other


def base_state():
    check(
        BASE.is_file()
        and hashlib.sha256(BASE.read_bytes()).hexdigest()
        == "89caf00db0c6c2e4f396c4567f9133cf2fbdbd4dba3ad2b389dd12860cf18e78",
        "different mesh release",
    )
    ip, original, standby = policy()
    state = report("C", original, standby)
    check(
        state["relay_seen"] and state["transport_up"] and state["original_up"] == 1,
        "need two healthy connections",
    )
    check(
        not TEMP.exists()
        and not TEMP.is_symlink()
        and not field(MESH, "IPAddressAllow")
        and not field(MESH, "IPAddressDeny")
        and not field(MESH, "DropInPaths"),
        "other service policy",
    )
    pids = tuple(int(field(unit, "MainPID")) for unit in (MESH, APP))
    check(all(pid > 1 for pid in pids), "missing C service")
    return ip, pids


def undo():
    ip, *_ = policy()
    active = field(MESH, "IPAddressDeny")
    if active:
        check(active in {ip, ip + "/32"}, "different runtime policy, review")
        run("systemctl", "set-property", "--runtime", MESH, "IPAddressDeny=")
    check(not field(MESH, "IPAddressDeny"), "runtime policy not reset")
    if TEMP.is_file() and not TEMP.is_symlink():
        lines = [
            line.strip()
            for line in TEMP.read_text().splitlines()
            if line.strip() and not line.startswith("#")
        ]
        check(
            lines and lines[0] == "[Service]" and all(s == "IPAddressDeny=" for s in lines[1:]),
            "unexpected policy file",
        )
        TEMP.unlink()
        run("systemctl", "daemon-reload")
    check(not TEMP.exists() and not field(MESH, "IPAddressDeny"), "review residual policy")
    print("C primary restriction removed", flush=True)


def test():
    ip, pids = base_state()
    here = str(Path(__file__).resolve())
    check(here == "/opt/clusterpilot-standby/standby_check.py", "wrong path")
    run(
        "systemd-run",
        "--quiet",
        "--collect",
        "--on-active=125s",
        "--timer-property=AccuracySec=1s",
        "--unit=" + NAME,
        "/usr/bin/python3",
        "-B",
        here,
        "restore",
    )
    run("systemctl", "is-active", NAME + ".timer")
    begin = time.monotonic()
    try:
        run("systemctl", "set-property", "--runtime", MESH, "IPAddressDeny=" + ip + "/32")
        check(field(MESH, "IPAddressDeny") in {ip, ip + "/32"}, "not applied")
        print("test started", int(time.time()), flush=True)
        for _ in range(46):
            if time.monotonic() - begin > 55:
                break
            routes = {r["hostname"]: r["next_hop_hostname"] for r in cli("C", "route")}
            observed = cli("C", "peer")
            if all(
                any(
                    p.get("ipv4") == f"10.247.63.{n}"
                    and p.get("cost") == "relay(2)"
                    and routes.get(p.get("hostname")) == RELAY
                    for p in observed
                )
                for n in (1, 2)
            ):
                print(
                    "C to A and B via D", round(time.monotonic() - begin, 2), int(time.time()), flush=True
                )
                time.sleep(43)
                return
            time.sleep(1)
        raise RuntimeError("standby not observed in time")
    finally:
        undo()
        run("systemctl", "stop", NAME + ".timer")
        for _ in range(35):
            try:
                check(pids == base_state()[1], "C process restarted")
                print("original connectors back, same PIDs", int(time.time()), flush=True)
                break
            except RuntimeError:
                time.sleep(1)
        else:
            raise RuntimeError("verify return of both links")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("verify", "restore", "test"))
    args = parser.parse_args()
    if args.action == "test":
        test()
    elif args.action == "restore":
        undo()
    else:
        base_state()
        print("C ready for controlled switch")
