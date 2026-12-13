"""Read local r7 evidence. Run over the authorized maintenance channel on A/B/C.

Print only IDs, versions, timestamps and decision flags. Never export service
addresses, peer samples, keys or the contents of the grant or signed file.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import sys
import time

RELEASE = Path("/opt/clusterpilot-releases/20261213-r7")


def check(ok, text):
    if not ok:
        raise ValueError(text)


def events(path):
    with path.open("rb") as file:
        for line in file:
            if line.endswith(b"\n"):
                yield json.loads(line)


def report(role, requested=()):
    settings = json.loads((RELEASE / "settings.json").read_bytes())
    node = role != "A"
    check(settings.get("node", "A") == role, "wrong host")
    log = Path(settings["audit_file"])
    roster = (log.parent / "device" if node else Path("/var/lib/clusterpilot-device-feed")) / "current.signed"
    raw = roster.read_bytes()
    state = json.loads(raw)["body"]["roster"]
    now = time.time()
    check(state["issued_unix"] <= now < state["expires_unix"] <= state["issued_unix"] + 604800, "invalid time")
    rows = {}
    seen = set()
    for row in events(log):
        action = row.get("action")
        rid = row.get("request_id")
        if action in ("device_roster", "read_window") and row.get("source") == "A":
            if action == "read_window" and row.get("node") != "C":
                continue
            if action == "device_roster" and row.get("node") not in ("B", "C"):
                continue
            if action == "device_roster":
                receipt = row.get("roster" if node else "device_roster")
                good = receipt == dict(node=row["node"], version=state["version"],
                                       expires_unix=state["expires_unix"], sha256=hashlib.sha256(raw).hexdigest())
            else:
                good = row.get("version") == 3 if node else row["read_window"]["scope"]["version"] == 3
            if good or not node:
                check(re.fullmatch("[0-9a-f]{32}", rid or ""), "invalid request id")
                rows[row["node"] + "_" + action] = dict(id=rid, accepted=good and row["result"] == "ok")
        if role == "C" and rid in requested:
            check(rid not in seen and row["source"] == "B" and row["node"] == "C"
                  and row["agent"] == "observer" and row["action"] in ("hostname", "resources")
                  and row["result"] == "ok" and row["version"] == 3
                  and 0 < row["device_version"] <= state["version"]
                  and row.get("sampled_at") and row.get(row["action"]), "unconfirmed device read")
            seen.add(rid)
    check(seen == set(requested), "missing read")
    if role == "C":
        current = json.loads(Path(str(log) + ".policy").read_bytes())
        grant = current["windows"]["grants"]["B/observer"]["grant"]
        check(current["device_required"] is True and current["version"] == 3 and grant["version"] == 3
              and grant["node"] == "C" and grant["source"] == "B" and grant["agent"] == "observer"
              and grant["read_hostname"] and grant["read_resources"]
              and grant["expires_unix"] - grant["issued_unix"] == 604800
              and grant["issued_unix"] <= now < grant["expires_unix"], "confirmation pending")
    expected = {"B_device_roster", "C_device_roster", "C_read_window"}
    if node:
        expected = {k for k in expected if k.startswith(role)}
    check(set(rows) == expected and all(row["accepted"] for row in rows.values()), "receipt not current")
    return dict(version=state["version"], receipts=rows, verified_reads=len(seen))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("role", choices=("A", "B", "C"))
    p.add_argument("ids", nargs="*")
    args = p.parse_args()
    try:
        print(json.dumps(report(args.role, args.ids)))
    except (ValueError, KeyError, TypeError, OSError) as exc:
        sys.exit("local evidence unavailable: " + type(exc).__name__)
