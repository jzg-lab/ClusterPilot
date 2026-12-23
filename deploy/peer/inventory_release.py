"""Create the owner-only initial inventory before switching the web link.

Only the operator can supply dated, approved summaries here. On subsequent
starts the gateway opens the existing SQLite file and cannot import an archive.
"""
import json
import os
from pathlib import Path
import re
import subprocess
import time
import tempfile


def require(ok):
    if not ok:
        raise ValueError("review owner enrollment and initial inventory")


def prepare(members, batch, now):
    require(set(batch) == {"collectors", "snapshots"} and len(members) == 4
            and [m["node"] for m in members] == list("ABCD"))
    checks = {e["node"]: e for e in batch["collectors"]}
    records = {r["node"]: r for r in batch["snapshots"]}
    require(len(checks) == len(batch["collectors"]) == 3 and set(checks) == set("ABC"))
    require(len(records) == len(batch["snapshots"]) == 4 and set(records) == set("ABCD"))
    require(len({c["digest"] for c in checks.values()}) == 3
            and len({c["until"] for c in checks.values()}) == 1)
    require(len({r["request_id"] for r in records.values()}) == 4)
    for m in members:
        node = m["node"]
        m["until"] = 0
        if node != "D":
            c = checks[node]
            require(set(c) == {"node", "until", "digest"} and now < c["until"] <= now + 7 * 86400
                    and re.fullmatch("[0-9a-f]{64}", c["digest"]))
            m.update(c)
        record = records[node]
        require(set(record) == {"node", "request_id", "services"}
                and re.fullmatch("[0-9a-f]{32}", record["request_id"]))
        report = record["services"]
        require(report["profile"] == m["profile"] and now - 86400 <= report["observed"] <= now
                and {r["source"] for r in report["coverage"] if r["ok"]} == set(m["sources"]))
        # Bind only the units independently registered in this release.
        # The input is from the owner's verified management channel.
        for name, ref in m["units"].items():
            matches = [r for r in report["items"] if r["source"] == "systemd" and r["role"] == name]
            require(len(matches) == 1 and matches[0]["running"] == 1)
            matches[0]["identity"] = "registered-" + str(ref)
    return members, batch["snapshots"]


def seed(stage, web, graph, policy, stream):
    raw = stream.read(1048577)
    require(len(raw) <= 1048576)
    members, records = prepare(json.loads((stage / "members.json").read_bytes()),
                               json.loads(raw), int(time.time()))
    config = web / "enrollment.json"
    # Contains one-way verifiers only. No machine tokens or owner receipts.
    with config.open("xb") as f:
        os.fchmod(f.fileno(), 0o644)
        f.write(json.dumps(members, separators=(",", ":")).encode())
        f.flush()
        os.fsync(f.fileno())
    identity = policy.stat()
    require(identity.st_uid != 0 and identity.st_uid == identity.st_gid)
    data = graph.parent / "inventory-21"
    # DynamicUser puts the running service under /var/lib/private on the
    # host. SQLite canonicalizes paths before opening. A private staging
    # directory lets us build without traversing that protected parent.
    require(not os.path.lexists(data) and web.parent.stat().st_dev == graph.stat().st_dev)
    work = Path(tempfile.mkdtemp(prefix=".seed-21-", dir=web.parent))
    os.chown(work, identity.st_uid, identity.st_gid)
    result = subprocess.run(
        [web / "clusterpilot-services", "--seed", config, work],
        cwd=graph, user=identity.st_uid, group=identity.st_gid, extra_groups=[], umask=0o077,
        env={}, capture_output=True, input=json.dumps(records).encode(), timeout=90, check=True)
    results = [json.loads(line) for line in result.stdout.splitlines()]
    require(len(results) == 4 and {r["node"] for r in results if r["result"]["complete"]} == set("ABCD"))
    require({r["result"]["task"] for r in results} == {r["request_id"] for r in records})
    db = work / "services.sqlite"
    require(db.is_file() and not db.is_symlink() and db.stat().st_nlink == 1
            and db.stat().st_uid == identity.st_uid and not db.stat().st_mode & 0o077)
    require(not os.path.lexists(data))
    work.rename(data)
    print("initial owner inventory", {r["node"]: len(r["services"]["items"]) for r in records})
