"""Owner-only, historical receipt view. No capability to authenticate as another caller."""
from datetime import datetime
import json
from pathlib import Path
import re
import time

# The pilot is only for the existing, explicitly approved B / observer -> C pair.
# Include neither service results nor hashes of short hostnames in the export.
SCOPE = {"source": "B", "agent": "observer", "target": "C"}
STATES = frozenset(("matching_sample", "matching_refusal", "source_missing", "target_missing",
                   "conflicting_records", "different_outcomes", "identity_mismatch", "sample_mismatch",
                   "expired_at_target", "sample_not_received", "needs_review"))
FIELDS = ("request_id", "state", "target_version", "sampled_at", "recorded_at", "action")
LIMIT = 40
HISTORY = Path(__file__).resolve().parent.parent / "owner-receipts.json"


def clean(row):
    if (row["action"] not in ("hostname", "resources") or row["state"] not in STATES
            or not re.fullmatch(r"[a-fA-F0-9]{32}", row["request_id"])):
        raise ValueError("unexpected record")
    for field in ("sampled_at", "recorded_at"):
        stamp = row[field]
        if stamp is not None:
            if not re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{9}Z", stamp):
                raise ValueError("unexpected time")
            datetime.fromisoformat(stamp[:19])
    version = row["target_version"]
    if version is not None and (type(version) is not int or not 0 <= version <= 2**53-1):
        raise ValueError("incorrect version")
    if (row["state"] == "matching_sample") != bool(row["sampled_at"]):
        raise ValueError("unexpected sample")
    return {f: row[f] for f in FIELDS}


def project(records):
    rows = [clean(r) for r in records if all(r.get(k) == v for k, v in SCOPE.items())]
    rows.sort(key=lambda r: (r["recorded_at"] or "", r["request_id"]), reverse=True)
    return dict(SCOPE, generated_at=int(time.time()), rows=rows[:LIMIT])


def load_history(nodes, path=None):
    if not {"B", "C"}.issubset({n.get("id") for n in nodes}):
        return None
    try:
        with (path or HISTORY).open("rb") as f:
            data = f.read(65537)
        if len(data) > 65536:
            return None
        value = json.loads(data)
        if any(value[k] != v for k, v in SCOPE.items()):
            return None
        stamp = value["generated_at"]
        if type(stamp) is not int or not 0 < stamp <= time.time()+10:
            return None
        rows = [clean(r) for r in value["rows"]]
        if not 0 < len(rows) <= LIMIT or len({r["request_id"] for r in rows}) != len(rows):
            return None
        return dict(SCOPE, generated_at=stamp, rows=rows)
    except (OSError, KeyError, ValueError, TypeError, RecursionError):
        return None
