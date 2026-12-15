"""Match authorized caller and target exports without reissuing any requests.

The importer trusts the administrator's two authenticated delivery channels.
Neither a matching digest nor a request ID authenticates the exporting host.
No hostname, resource value, service token or raw HTTP payload leaves an exporter.
"""
import argparse
from contextlib import closing
from datetime import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import sys

ID = re.compile(r"[A-Za-z0-9_-]{1,64}")
REQUEST = re.compile(r"[0-9a-fA-F]{32}")
DIGEST = re.compile(r"[0-9a-f]{64}")
ACTIONS = ("hostname", "resources")
REFUSALS = {"forbidden", "read_window_expired", "read_window_missing", "read_window_withdrawn", "clock_uncertain"}
OUTCOMES = {"ok", "forbidden", "unreachable", "node_error", "node_identity_error",
            "service_identity_error", "unauthenticated", "invalid_request_id", "invalid_deadline", "request_expired", "uncertain",
            "read_window_missing", "read_window_expired", "read_window_withdrawn", "read_window_unavailable", "clock_uncertain"}


def timestamp(value):
    pattern = r"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.(\d{1,9}))?Z"
    match = re.fullmatch(pattern, value) if isinstance(value, str) else None
    if not match:
        return None
    try:
        datetime.fromisoformat(match[1])
    except ValueError:
        return None
    return match[1] + "." + (match[2] or "").ljust(9, "0") + "Z"


def same_time(a, b):
    return bool(timestamp(a)) and timestamp(a) == timestamp(b)


def sample_digest(row):
    field = row["action"]
    sample = row.get(field)
    if field == "hostname":
        if not isinstance(sample, str) or not sample:
            return None
    else:
        if not isinstance(sample, dict):
            return None
        for key in ("os", "arch"):
            if not isinstance(sample.get(key), str) or not ID.fullmatch(sample[key]):
                return None
        for key in ("cpu_threads", "memory_total_bytes", "memory_available_bytes",
                    "disk_total_bytes", "disk_available_bytes"):
            if type(sample.get(key)) is not int or sample[key] < 0:
                return None
        if (not sample["cpu_threads"] or not sample["disk_total_bytes"] or not sample["memory_total_bytes"]
                or sample["memory_available_bytes"] > sample["memory_total_bytes"]
                or sample["disk_available_bytes"] > sample["disk_total_bytes"]):
            return None
    return hashlib.sha256(json.dumps(sample, separators=(",", ":"), sort_keys=True).encode()).hexdigest()


def normalize(row, source, target, role, exported=False):
    if not isinstance(row, dict):
        raise ValueError("expected an object")
    if row.get("source") != source or row.get("node") != target or row.get("action") not in ACTIONS:
        return None
    request = row.get("request_id")
    if not isinstance(request, str) or not REQUEST.fullmatch(request):
        return None
    agent = row.get("agent")
    if not isinstance(agent, str) or not ID.fullmatch(agent) or row.get("result") not in OUTCOMES:
        raise ValueError("invalid principal or outcome")
    if exported:
        if row.get("role") != role:
            raise ValueError("export role mismatch")
        digest = row.get("sample_digest")
        if digest is not None and (not isinstance(digest, str) or not DIGEST.fullmatch(digest)):
            raise ValueError("invalid digest")
    else:
        digest = sample_digest(row)
    version = row.get("version")
    if version is not None and (type(version) is not int or version < 0):
        raise ValueError("invalid service version")
    return dict(role=role, source=source, node=target, request_id=request, agent=agent,
                action=row["action"], result=row["result"], at=timestamp(row.get("at")),
                version=version, sampled_at=timestamp(row.get("sampled_at")), sample_digest=digest)


def extract(log, source, target, role, exported=False):
    for number, line in enumerate(log, 1):
        if not line.endswith(b"\n"):
            if exported:
                raise ValueError(f"{role} export line {number}: truncated")
            break
        try:
            entry = normalize(json.loads(line), source, target, role, exported)
        except (ValueError, TypeError) as exc:
            raise ValueError(f"{role} journal line {number}: invalid record") from exc
        if entry:
            yield entry


def rows(path, source, target, role, exported=False):
    if str(path) == "-":
        yield from extract(sys.stdin.buffer, source, target, role, exported)
    else:
        with path.open("rb") as log:
            yield from extract(log, source, target, role, exported)


def reconcile(source, target, entries):
    sides = {"source": {}, "target": {}}
    conflicts = set()
    for entry in entries:
        side, key = sides[entry["role"]], entry["request_id"]
        if key in side and side[key] != entry:
            conflicts.add(key)
        else:
            side[key] = entry
    sent, received = sides.values()
    for request in sorted(sent.keys() | received.keys()):
        left, right = sent.get(request), received.get(request)
        if request in conflicts:
            state = "conflicting_records"
        elif left is None:
            state = "source_missing"
        elif right is None:
            state = "target_missing"
        elif left["agent"] != right["agent"] or left["action"] != right["action"]:
            state = "identity_mismatch"
        elif (left["result"] == "unreachable" and not left["sample_digest"] and not left["sampled_at"]
              and right["result"] == "request_expired" and not right["sample_digest"] and not right["sampled_at"]):
            state = "expired_at_target"
        elif (left["result"] == "unreachable" and not left["sample_digest"] and not left["sampled_at"]
              and right["result"] == "ok" and right["sample_digest"] and right["sampled_at"]):
            state = "sample_not_received"
        elif left["result"] != right["result"]:
            state = "different_outcomes"
        elif left["result"] == "ok":
            confirmed = (left["sample_digest"] and left["sample_digest"] == right["sample_digest"]
                         and same_time(left["sampled_at"], right["sampled_at"]))
            state = "matching_sample" if confirmed else "sample_mismatch"
        elif left["result"] in REFUSALS or left["result"] == "request_expired":
            state = "matching_refusal" if all(not r["sample_digest"] and not r["sampled_at"]
                                              for r in (left, right)) else "needs_review"
        else:
            state = "needs_review"
        item = left or right
        record = dict(source=source, target=target, action=item["action"], agent=item["agent"],
                      request_id=request, state=state, target_version=right["version"] if right else None,
                      recorded_at=item.get("at"),
                      sampled_at=item["sampled_at"] if state == "matching_sample" else None,
                      source_result=left["result"] if left else None, target_result=right["result"] if right else None)
        # A target decision proves arrival only. Keep this a mismatch, even if
        # the target refused: the caller did not receive a matching response.
        if (state == "different_outcomes" and left["result"] == "unreachable" and right["result"] in REFUSALS
                and all(not row["sample_digest"] and not row["sampled_at"] for row in (left, right))):
            record.update(detail="refusal_not_received", target_recorded_at=right.get("at"))
        yield record


def compare(source, target, source_path, target_path):
    records = (entry for role, path in (("source", source_path), ("target", target_path))
               for entry in rows(path, source, target, role))
    yield from reconcile(source, target, records)


def merge(path, source, target, entries):
    # Preserve both sides, including contradictory reports. No last-write-wins.
    with closing(sqlite3.connect(path, timeout=10)) as db, db:
        db.execute("""CREATE TABLE IF NOT EXISTS receipts (
            source TEXT NOT NULL, target TEXT NOT NULL, event TEXT NOT NULL,
            PRIMARY KEY (source, target, event)) WITHOUT ROWID""")
        for item in entries:
            db.execute("INSERT OR IGNORE INTO receipts VALUES (?,?,?)",
                       (source, target, json.dumps(item, sort_keys=True, separators=(",", ":"))))
        raw = db.execute("SELECT event FROM receipts WHERE source=? AND target=? ORDER BY event", (source, target))
        return list(reconcile(source, target, (json.loads(row[0]) for row in raw)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source")
    parser.add_argument("target")
    parser.add_argument("files", nargs="*", type=Path)
    parser.add_argument("--role", choices=["source", "target"])
    parser.add_argument("--ledger", type=Path, help="read a ledger, or import one normalized peer stream by role")
    args = parser.parse_args()
    if not (ID.fullmatch(args.source) and ID.fullmatch(args.target)) or args.source == args.target:
        parser.error("supply two different valid node IDs")
    if len(args.files) != (1 if args.role else 0 if args.ledger else 2):
        parser.error("expected two raw logs, one stream with --role, or no input for ledger inspection")
    os.umask(0o077)
    try:
        if args.ledger:
            records = rows(args.files[0], args.source, args.target, args.role, True) if args.role else ()
            output = merge(args.ledger, args.source, args.target, records)
        elif args.role:
            output = rows(args.files[0], args.source, args.target, args.role)
        else:
            output = compare(args.source, args.target, *args.files)
        for row in output:
            print(json.dumps(row, sort_keys=True))
    except (OSError, ValueError, sqlite3.Error) as exc:
        print(exc, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
