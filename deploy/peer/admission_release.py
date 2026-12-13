"""Install the restricted B observation or A's bounded standby publisher.
Run only from the verified, root-owned release. No change to EasyTier itself.
"""
import argparse
import base64
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import time

BASE = Path("/opt/clusterpilot-admission")
SYSTEM = Path("/etc/systemd/system")
SOURCE = "clusterpilot-admission-source.service"
MONITOR = "clusterpilot-admission-monitor.service"
PUBLISHER = "clusterpilot-admission-publisher.service"
LINKS = Path("/opt/clusterpilot-links")
BACKUP = "clusterpilot-protect-admission-"
GENERIC = "clusterpilot-links.service"
DROPIN = SYSTEM / (GENERIC + ".d") / "80-clusterpilot-observation.conf"
OVERRIDE = ("[Service]\nExecStart=\nExecStart=" + str(BASE) +
            "/clusterpilot-links serve /opt/clusterpilot-links/easytier-cli\n").encode()
if __name__ == "__main__":
    sys.path.insert(0, str(BASE))

from admission_source import require, canonical, unique


def run(*args, payload=b""):
    return subprocess.run(args, input=payload, cwd=BASE, capture_output=True, check=True, timeout=40).stdout


def install(path, data):
    with path.open("xb") as f:
        os.fchmod(f.fileno(), 0o644)
        f.write(data)
        f.flush()
        os.fsync(f.fileno())


def safety(role):
    name = BACKUP + role.lower()
    run("systemd-run", "--quiet", "--collect", "--on-active=12m", "--timer-property=AccuracySec=1s",
        "--unit=" + name, "/usr/bin/python3", "-IB", str(BASE / "admission_release.py"), role, "rollback")
    run("systemctl", "is-active", name + ".timer")


def rollback(role):
    if role == "B":
        run("systemctl", "disable", "--now", SOURCE)
        if DROPIN.exists():
            require(not DROPIN.is_symlink() and DROPIN.read_bytes() == OVERRIDE)
            DROPIN.unlink()
            run("systemctl", "daemon-reload")
            run("systemctl", "restart", GENERIC)
    else:
        run("systemctl", "disable", "--now", MONITOR)
        run("systemctl", "stop", PUBLISHER)


def start_b(action):
    if action == "prepare":
        require(not DROPIN.exists() and not (SYSTEM / SOURCE).exists())
        run("systemctl", "is-active", GENERIC)
        run("/usr/bin/python3", "-IB", BASE / "admission_source.py", "check")
        DROPIN.parent.mkdir(exist_ok=True, mode=0o755)
        DROPIN.parent.chmod(0o755)
        install(SYSTEM / SOURCE, (BASE / SOURCE).read_bytes())
        run("systemctl", "daemon-reload")
        return
    if action == "activate":
        safety("B")
        run("systemctl", "enable", "--now", SOURCE)
        install(DROPIN, OVERRIDE)
        run("systemctl", "daemon-reload")
        run("systemctl", "restart", GENERIC)
        return
    run("systemctl", "is-active", SOURCE)
    run("systemctl", "is-active", GENERIC)
    require(DROPIN.read_bytes() == OVERRIDE)
    path = Path("/run/clusterpilot-admission-source/commitment")
    require(time.time() - path.stat().st_mtime < 45)
    require(path.read_bytes() == run("/usr/bin/python3", "-IB", BASE / "admission_source.py", "commitment").strip())


def config_a():
    control = Path("/etc/clusterpilot/easytier.env")
    require(not control.is_symlink() and not control.stat().st_mode & 0o077 and control.stat().st_uid == 0)
    names = [s for s in control.read_text().splitlines() if s and not s.startswith("#")]
    require(len(names) == 2 and {s.partition("=")[0] for s in names} == {"ET_NETWORK_NAME", "ET_NETWORK_SECRET"})
    network = next(s.split("=", 1)[1] for s in names if s.startswith("ET_NETWORK_NAME="))
    require(re.fullmatch(r"[a-zA-Z0-9._-]{1,128}", network))
    core = Path("/opt/clusterpilot/bin/easytier-core")
    require(hashlib.sha256(core.read_bytes()).hexdigest() ==
            "35b854e0c5853c02733870488c977200f6aa06d09c08d5dc7f9f9e150e7be8d5")
    peers = json.loads(run(core.with_name("easytier-cli"), "-p", "127.0.0.1:15888", "-o", "json", "peer"))
    require({p["ipv4"] for p in peers} == {"", "10.247.63.1", "10.247.63.2", "10.247.63.3", "10.247.63.10"})
    require(not run("ss", "-ltnH", "sport = :17461").strip())
    inputs = json.loads(Path("/opt/clusterpilot-standby/endpoints.json").read_bytes())
    relay = ipaddress.IPv4Address(inputs["relay"])
    require(relay.is_global and not relay.is_multicast and inputs["role"] == "A")
    require(run("timedatectl", "show", "-p", "NTPSynchronized", "--value").strip() == b"yes")
    return dict(core=str(core), verifier=str(BASE / "clusterpilot-membership"), network=network,
                ip="10.247.63.250", rpc=17461, relay=str(relay), port=21776)


def start_a(action):
    import admission_monitor as monitor
    if action == "prepare":
        conf = config_a()
        require(monitor.proof() is not None)
        require(not any(os.path.lexists(p) for p in (
            SYSTEM / PUBLISHER, SYSTEM / MONITOR, monitor.STATE, "/var/lib/clusterpilot-admission-publisher",
            "/var/lib/private/clusterpilot-admission-publisher",
        )))
        snapshot = json.loads(sys.stdin.buffer.read(8193), object_pairs_hook=unique)
        require(set(snapshot) == {"observed_unix", "members"})
        for row in snapshot["members"]:
            require(set(row) == {"id", "pubkey", "created_at_unix", "expiry_unix"})
        monitor.STATE.mkdir(mode=0o700)
        monitor.initialize(conf["network"], snapshot)
        monitor.atomic(monitor.STATE / "publisher.json", canonical(conf))
        monitor.atomic(monitor.STATE / "identity.env",
                       b"ET_LOCAL_PRIVATE_KEY=" + base64.b64encode(secrets.token_bytes(32)) + b"\n")
        install(SYSTEM / MONITOR, (BASE / MONITOR).read_bytes())
        install(SYSTEM / PUBLISHER, (BASE / (PUBLISHER + ".in")).read_text().replace(
            "@RELAY@", conf["relay"]).encode())
        run("systemctl", "daemon-reload")
        return
    if action == "activate":
        policy, _ = monitor.latest()
        evidence = monitor.proof()
        require(evidence and evidence[0] == monitor.commitment(policy["members"]))
        require(config_a() == json.loads((monitor.STATE / "publisher.json").read_bytes()))
        safety("A")
        run("systemctl", "enable", "--now", MONITOR)
        return
    run("systemctl", "is-active", MONITOR)
    run("systemctl", "is-active", PUBLISHER)
    policy, raw = monitor.latest()
    require(not monitor.STOP.exists() and (monitor.STATE / "current.signed").read_bytes() == raw)
    require(monitor.online(policy) == "running")
    require(monitor.command("latest", monitor.SIGNER)["version"] == policy["version"])
    status = json.loads((monitor.RUN / "status.json").read_bytes())
    require(status["state"] == "running" and 0 <= time.time() * 1000 - status["observedAtMs"] < 40000)
    print("verified publisher generation", policy["version"], "members", len(policy["members"]))


def main(role, action):
    require(os.geteuid() == 0 and BASE == Path(__file__).resolve().parent
            and BASE.stat().st_uid == 0 and not BASE.stat().st_mode & 0o022)
    os.umask(0o077)
    if action == "rollback":
        rollback(role)
        return
    require(role == json.loads(Path("/opt/clusterpilot-standby/endpoints.json").read_bytes())["role"])
    run("sha256sum", "--strict", "-c", "SHA256SUMS")
    (start_a if role == "A" else start_b)(action)
    if action == "confirm":
        timer = BACKUP + role.lower() + ".timer"
        run("systemctl", "is-active", timer)
        run("systemctl", "stop", timer)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("role", choices=("A", "B"))
    parser.add_argument("action", choices=("prepare", "activate", "verify", "confirm", "rollback"))
    options = parser.parse_args()
    try:
        main(options.role, options.action)
        print(options.role, options.action, "OK")
    except (OSError, KeyError, TypeError, ValueError, subprocess.SubprocessError) as exc:
        import traceback
        line = traceback.extract_tb(exc.__traceback__)[-1].lineno
        raise SystemExit(f"admission step failed {type(exc).__name__} at {line}") from None
