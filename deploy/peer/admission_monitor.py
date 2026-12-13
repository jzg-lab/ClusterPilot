"""A-only, local monitor for a pre-approved fallback publisher.

Only a fresh B signature over the exact existing public set can renew a
publication. A changed set latches the backup off until operator review.
The monitor makes no network requests and never loads the original mesh secret.
"""
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import time

BASE = Path("/opt/clusterpilot-admission")
STATE = Path("/var/lib/clusterpilot-admission-monitor")
RUN = Path("/run/clusterpilot-admission-monitor")
SIGNER = STATE / "signer"
APPROVAL = STATE / "approved.json"
STOP = STATE / "blocked"
PROOF = Path("/run/clusterpilot-web/admission-proof.json")
UNIT = "clusterpilot-admission-publisher.service"
MARKER = Path("/run/clusterpilot-admission-publisher/state.json")
VERIFY = BASE / "clusterpilot-membership"
LINKS = BASE / "clusterpilot-links"

if __name__ == "__main__":
    sys.path.insert(0, str(BASE))

from admission_source import require, canonical, unique, commitment


def atomic(path, content, mode=0o600):
    fd, pending = tempfile.mkstemp(dir=path.parent)
    try:
        with os.fdopen(fd, "wb") as stream:
            os.fchmod(stream.fileno(), mode)
            stream.write(content)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(pending, path)
        sync = os.open(path.parent, os.O_RDONLY)
        try:
            os.fsync(sync)
        finally:
            os.close(sync)
    finally:
        Path(pending).unlink(missing_ok=True)


def run(*args, payload=b""):
    return subprocess.run(args, input=payload, capture_output=True, timeout=15, check=True,
                          env={"PATH": "/usr/sbin:/usr/bin:/sbin:/bin", "LANG": "C"}).stdout


def command(*args, payload=b""):
    return json.loads(run(VERIFY, *args, payload=payload))


def small(path):
    # The caller is privileged but the producer is not. Never follow a
    # symlink, block on a FIFO or accept an unbounded file.
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as f:
        meta = os.fstat(fd)
        require(stat.S_ISREG(meta.st_mode) and meta.st_nlink == 1 and not meta.st_mode & 0o022)
        raw = f.read(8193)
        require(len(raw) <= 8192)
        return raw


def proof():
    try:
        raw = small(PROOF)
        line = run(LINKS, "proof", payload=raw)
    except (OSError, ValueError, subprocess.SubprocessError):
        return None
    digest, stamp = line.decode("ascii").strip().split(" ")
    return digest, int(stamp)


def latest():
    floor = json.loads((SIGNER / "floor.json").read_bytes())
    require(type(floor) is int and floor > 0)
    record = (SIGNER / f"{floor:020}.signed").read_bytes()
    policy = json.loads(record, object_pairs_hook=unique)["policy"]
    require(policy["version"] == floor)
    return policy, record


def initialize(network, snapshot):
    require(set(snapshot) == {"observed_unix", "members"})
    now = int(time.time())
    require(0 <= now - snapshot["observed_unix"] <= 60 and len(snapshot["members"]) == 2)
    digest = commitment(snapshot["members"])
    live = proof()
    require(live is not None and live[0] == digest and 0 <= now - live[1] <= 20)
    require(not any(p.exists() for p in (SIGNER, APPROVAL, STOP, STATE / "current.signed")))
    command("keygen", SIGNER, network)
    observed = min(snapshot["observed_unix"], live[1])
    approved = dict(network=network, version=1, issued_unix=observed, expires_unix=observed + 604800,
                    members=snapshot["members"])
    atomic(APPROVAL, canonical(approved))
    signed = command("sign", SIGNER, APPROVAL)
    require(signed["version"] == 1)
    atomic(STATE / "current.signed", latest()[1])


def choose(policy, expected, observation, now, blocked=False):
    """No new authority on stale evidence, clock rollback or a missing contact."""
    if blocked or now < policy["issued_unix"]:
        return "blocked"
    if observation is not None:
        digest, stamp = observation
        if digest != expected:
            return "blocked"
    if (now >= policy["expires_unix"] or
            any(m["expiry_unix"] <= now for m in policy["members"])):
        return "expired"
    if (observation and 0 <= now - stamp <= 20
            and stamp >= policy["issued_unix"] + 86400):
        return "renew"
    return "retain"


def publish_status(policy, state):
    atomic(RUN / "status.json", canonical(dict(
        observedAtMs=int(time.time()*1000), expiresAtMs=policy["expires_unix"] * 1000,
        generation=policy["version"], state=state,
    )), 0o644)


def online(policy):
    try:
        status = json.loads(small(MARKER))
        if (status["version"] != policy["version"] or status["active_members"] != len(policy["members"])
                or not 0 <= time.time() - status["observed_unix"] <= 9 or time.time() >= status["stop_unix"]):
            return "pending"
        info = json.loads((STATE / "publisher.json").read_bytes())
        endpoint = info["relay"] + ":" + str(info["port"])
        # Match the dedicated dynamic service identity. The supervisor has
        # no ptrace access, so ss -p cannot see the child process on Linux.
        uid = MARKER.parent.stat().st_uid
        require(uid not in (0, 65534) and uid == MARKER.stat().st_uid)
        if not any(endpoint in row.split() and f"uid:{uid}" in row.split()
                   for row in run("ss", "-tnHe", "state", "established").decode().splitlines()):
            return "unreachable"
        return "running"
    except (OSError, ValueError, TypeError, KeyError, subprocess.SubprocessError):
        return "pending"


def tick():
    approved = json.loads(APPROVAL.read_bytes())
    policy, raw = latest()
    require(policy["network"] == approved["network"] and policy["members"] == approved["members"])
    observed = proof()
    now = int(time.time())
    action = choose(policy, commitment(approved["members"]), observed, now, STOP.exists())
    if action in ("blocked", "expired"):
        if not STOP.exists():
            atomic(STOP, canonical(dict(reason=action, version=policy["version"], at=now)))
        run("systemctl", "stop", UNIT)
        publish_status(policy, json.loads(STOP.read_bytes())["reason"])
        return
    if action == "renew":
        # The digest and version checks also detect a concurrent publication.
        feedback = command("latest", SIGNER)
        change = canonical(dict(observed_unix=observed[1], members=approved["members"]))
        command("renew", SIGNER, feedback["digest"], payload=change)
        policy, raw = latest()
    handoff = STATE / "current.signed"
    if not handoff.is_file() or handoff.read_bytes() != raw:
        atomic(handoff, raw)
    state = online(policy)
    if state == "pending":
        run("systemctl", "restart", UNIT)
    publish_status(policy, state)


def main():
    require(os.geteuid() == 0 and Path(__file__).resolve().parent == BASE)
    os.umask(0o077)
    while True:
        try:
            tick()
        except (ValueError, KeyError, OSError, TypeError, subprocess.SubprocessError):
            # A local control failure must not result in an unbounded process.
            # The child independently checks the signed statement and clock.
            print("review standby publisher and signed state", flush=True)
        time.sleep(10)


if __name__ == "__main__":
    main()
