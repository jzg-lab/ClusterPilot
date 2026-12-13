"""Project A's receipts for the owner-only status API. This never grants access or contacts a peer."""
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import tempfile
import time

BASE = Path("/opt/clusterpilot-releases/20261213-r7")
AUDIT = Path("/var/lib/clusterpilot-controller/audit.jsonl")
ROSTER = Path("/var/lib/clusterpilot-device-feed/current.signed")
DEST = Path("/run/clusterpilot-read-status/status.json")
LIMIT = 2 * 1024 * 1024
WEEK = 604800
SCOPE = dict(node="C", version=3, source="B", agent="observer", read_hostname=True, read_resources=True)
ROUTE = dict(source="B", target="C", service="node-read-v1")


def check(value):
    if not value:
        raise ValueError("invalid public status input")


def read_file(path, limit, tail=False):
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as f:
        st = os.fstat(f.fileno())
        check(stat.S_ISREG(st.st_mode) and not st.st_mode & 0o022)
        if tail and st.st_size > limit:
            f.seek(-limit, os.SEEK_END)
            f.readline(limit)
        data = f.read(limit + 1)
        check(len(data) <= limit)
        return data


def latest(raw, now):
    events = {}
    for line in raw.splitlines(keepends=True):
        if not line.endswith(b"\n"):
            continue
        row = json.loads(line)
        check(isinstance(row, dict))
        action = row.get("action")
        node = row.get("node")
        if action not in ("device_roster", "read_window") or node not in ("B", "C"):
            continue
        if row.get("source") != "A" or row.get("agent") != "controller":
            continue
        rid = row["request_id"]
        check(re.fullmatch("[0-9a-f]{32}", rid))
        stamp = datetime.datetime.fromisoformat(row["at"].replace("Z", "+00:00"))
        check(stamp.tzinfo is not None and stamp.timestamp() <= now + 1)
        events[(node, action)] = row
    return events


def snapshot(raw, audit, settings, now):
    plan = settings["read_windows"]
    check(len(plan) == 1 and plan[0] in (SCOPE, dict(SCOPE, withdraw=True))
          and settings["device_roster"] == dict(file=str(ROSTER), recipients=["C", "B"]))
    body = json.loads(raw)["body"]["roster"]
    check(body["network"] == "clusterpilot-server-reads-v1" and body["routes"] in ([], [ROUTE]))
    version = body["version"]
    start, end = body["issued_unix"], body["expires_unix"]
    check(type(version) is int and 0 < version < 2**53 and type(start) is type(end) is int
          and 0 < start <= now and 0 < end - start <= WEEK)
    deadlines = {m["id"]: m["expires_unix"] for m in body["devices"]}
    check(set(deadlines) <= {"B", "C"} and len(deadlines) == len(body["devices"])
          and all(type(v) is int and v > 0 for v in deadlines.values()))
    allowed = bool(body["routes"])
    if allowed:
        check(len(deadlines) == 2)
    device_until = min([end, *deadlines.values()])
    entries = latest(audit, now)
    recipients = []
    for node in ("B", "C"):
        row = entries.get((node, "device_roster"), {})
        want = dict(node=node, version=version, expires_unix=end, sha256=hashlib.sha256(raw).hexdigest())
        ok = row.get("result") == "ok" and row.get("device_roster") == want
        recipients.append(dict(node=node, confirmed=ok))
    event = entries.get(("C", "read_window"), {})
    report = event.get("read_window", {})
    check(isinstance(report, dict))
    withdrawing = plan[0].get("withdraw", False)
    acknowledged = (event.get("result") == report.get("result") == "ok"
                    and report.get("scope") == SCOPE and report.get("withdraw", False) == withdrawing
                    and event["request_id"] == report.get("confirmed_id") == report.get("attempt_id"))
    window = report.get("read_until_unix", 0) if acknowledged else 0
    if acknowledged:
        check(type(window) is int and type(report["confirmed_unix"]) is int
              and 0 < report["confirmed_unix"] <= now and
              ((withdrawing and window == 0) or (not withdrawing and window - report["confirmed_unix"] == WEEK)))
    return dict(observedAtMs=int(now * 1000), version=version, recipients=recipients,
                routeListed=allowed, deviceUntilMs=device_until * 1000, withdraw=withdrawing,
                windowConfirmed=acknowledged,
                windowUntilMs=window * 1000)


def update():
    now = time.time()
    raw = read_file(ROSTER, 65536)
    settings = read_file(BASE / "settings.json", 65536)
    status = snapshot(raw, read_file(AUDIT, LIMIT, tail=True), json.loads(settings), now)
    check(raw == read_file(ROSTER, 65536) and settings == read_file(BASE / "settings.json", 65536))
    fd, name = tempfile.mkstemp(dir=DEST.parent)
    try:
        with os.fdopen(fd, "w") as out:
            json.dump(status, out, separators=(",", ":"))
            out.flush()
            # Only decision flags and expiry times. No IDs, files, keys or samples.
            os.fchmod(fd, 0o644)
        os.replace(name, DEST)
    finally:
        Path(name).unlink(missing_ok=True)


if __name__ == "__main__":
    os.umask(0o077)
    while True:
        try:
            update()
        except (OSError, KeyError, AttributeError, TypeError, ValueError, OverflowError, RecursionError):
            DEST.unlink(missing_ok=True)
        time.sleep(10)
