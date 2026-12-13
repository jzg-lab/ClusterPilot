"""B-local comparison, with public output only through a private management pipe.

The credential DB stays on B. The network observer gets only a commitment to
the admitted keys, never this snapshot or a join credential.
"""
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import time

DB = Path("/var/lib/clusterpilot-easytier/credentials.json")
CLI = "/opt/clusterpilot/bin/easytier-cli"
RESTRICTIONS = dict(groups=[], allowed_proxy_cidrs=[], allow_relay=False, reusable=False)
PUBLIC = {"pubkey", "created_at_unix", "expiry_unix"}


def require(cond):
    if not cond:
        raise ValueError("review admission source")


def unique(rows):
    obj = dict(rows)
    require(len(rows) == len(obj))
    return obj


def canonical(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()


def commitment(entries):
    return hashlib.sha256(b"ClusterPilot approved members v1\x00" + canonical(entries)).hexdigest()


def project(data, runtime, now):
    require(type(data) is dict and 0 < len(data) <= 256)
    require(type(runtime) is dict and set(runtime) == {"credentials"})
    active = runtime["credentials"]
    require(type(active) is list and len(active) == len(data))
    expected, public = {}, []
    seen = set()
    for name in sorted(data):
        require(re.fullmatch(r"[a-zA-Z0-9._-]{1,128}", name))
        row = data[name]
        require(type(row) is dict and set(row) - {"secret"} == set(RESTRICTIONS) | PUBLIC)
        require(canonical({k: row[k] for k in RESTRICTIONS}) == canonical(RESTRICTIONS))
        pk = base64.b64decode(row["pubkey"], validate=True)
        require(len(pk) == 32 and pk != bytes(32) and pk not in seen)
        seen.add(pk)
        start, end = row["created_at_unix"], row["expiry_unix"]
        require(type(start) is int and type(end) is int and 0 < start <= now < end < 2**63)
        expected[name] = dict(credential_id=name, expiry_unix=end, **RESTRICTIONS)
        # Explicit field selection. No generic copy of the input record.
        public.append(dict(id=name, pubkey=row["pubkey"], created_at_unix=start, expiry_unix=end))
    for row in active:
        require(type(row) is dict and canonical(expected.pop(row["credential_id"])) == canonical(row))
    require(not expected)
    return public


def inspect():
    now = int(time.time())
    f = DB.lstat()
    require(stat.S_ISREG(f.st_mode) and f.st_uid == 0 and not f.st_mode & 0o077 and f.st_size < 1 << 20)
    raw = DB.read_bytes()
    live = subprocess.run([CLI, "-p", "127.0.0.1:15888", "-o", "json", "credential", "list"],
                          capture_output=True, timeout=3, check=True).stdout
    require(raw == DB.read_bytes() and 0 <= time.time() - now <= 5)
    members = project(json.loads(raw, object_pairs_hook=unique), json.loads(live, object_pairs_hook=unique), now)
    return dict(observed_unix=now, members=members)


def serve():
    root = Path("/run/clusterpilot-admission-source")
    require(root.resolve() == root and root.stat().st_uid == 0 and not root.stat().st_mode & 0o022)
    marker = root / "commitment"
    while True:
        try:
            data = inspect()
            status = commitment(data["members"])
        except (ValueError, KeyError, TypeError, RecursionError):
            # A positive mismatch blocks reuse. If the local RPC itself is
            # down, do not misrepresent that outage as a roster decision.
            status = "changed"
        except (OSError, subprocess.SubprocessError):
            status = ""
        if status:
            tmp = marker.with_suffix(".pending")
            tmp.write_text(status)
            tmp.chmod(0o644)
            tmp.replace(marker)
        else:
            marker.unlink(missing_ok=True)
        time.sleep(15)


if __name__ == "__main__":
    try:
        require(os.geteuid() == 0 and len(sys.argv) == 2)
        if sys.argv[1] == "serve":
            serve()
        data = inspect()
        if sys.argv[1] == "snapshot" and not sys.stdout.isatty():
            sys.stdout.buffer.write(canonical(data))
        elif sys.argv[1] == "commitment":
            print(commitment(data["members"]))
        elif sys.argv[1] == "check":
            print("confirmed restricted members", len(data["members"]))
        else:
            raise ValueError("unknown request")
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError, RecursionError):
        raise SystemExit("public roster confirmation unavailable") from None
