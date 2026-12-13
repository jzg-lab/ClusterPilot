"""Preview admission and expiry using a real, loopback-only Rust test node."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import json
from pathlib import Path
import secrets
import subprocess
import tempfile
import threading
import time

from easytier_lab import ROOT, check, stop, wait_for
from preview_handoff import Provider


def now():
    return int(time.time() * 1000)


def run(stack, directory):
    revision = subprocess.check_output(
        ["node", "ui/build.mjs", "--prepare", directory / "input.json"], text=True, cwd=ROOT
    ).strip()
    c = Provider(stack, directory, "C", revision)
    task = secrets.token_hex(16)
    archive = directory / "archive"
    archive.mkdir(mode=0o700)
    for deadline in (None, "", "1", "100000000000z", now() + 135_000):
        check(
            c.call("Mac", task, [400], deadline=deadline)["error"] == "invalid_deadline",
            "invalid deadline accepted",
        )
    check(c.call("Mac", task, [408], deadline=now() - 100)["error"] == "request_expired", "late admission")
    c.call("Watch", task, [404], get=True)
    check(not list(c.spool.glob("*.json")), "late request stored")

    c.hold.touch()
    barrier = threading.Barrier(6)
    cutoff = now() + 2000

    def submit(_):
        barrier.wait(timeout=5)
        return c.call("Mac", task, [200, 202], deadline=cutoff)

    with ThreadPoolExecutor(max_workers=6) as pool:
        responses = list(pool.map(submit, range(6)))
    admitted = responses[0]["accepted_request_id"]
    check(
        all(r["accepted_request_id"] == admitted and r["deadline_ms"] == cutoff for r in responses),
        "multiple receipts",
    )
    check(c.call("Other", task, [409])["error"] == "task_conflict", "other caller reused ID")
    check(
        c.call("Mac", task, [200], deadline=now() + 100_000)["deadline_ms"] == cutoff,
        "extended a pending job",
    )

    def expired(task_id):
        value = c.call("Watch", task_id, [200], get=True)
        return value if value["state"] == "expired" else None

    final = wait_for("expired before assembly", lambda: expired(task), 6)
    c.hold.unlink()
    check(final["finished_ms"] >= cutoff and not final["sha256"] and not final["size"], "bad expiry")
    check(c.call("Mac", task, [200], deadline=None) == final, "old receipt lost")
    c.call("Watch", task, [409], download=True)
    check(not list(c.spool.glob("*.html")), "unexpected artifact")
    rows = [json.loads(row) for row in (c.path / "events.jsonl").read_text().splitlines()]
    check(
        [r["request_id"] for r in rows if r["result"] == "admission_checked"] == [admitted],
        "duplicate work",
    )
    c.drain.touch()
    report = c.inspect(archive)
    check(
        report["blocked_tasks"] == 1 and report["tasks"][0]["status"] == "expired_receipt_missing",
        "lost expiry",
    )
    (archive / (task + ".json")).write_text(json.dumps(final))
    report = c.inspect(archive)
    check(
        report["blocked_tasks"] == 0 and report["tasks"][0]["status"] == "expired_receipt_preserved",
        "wrong state",
    )
    stop(c.proc)
    check(c.inspect(archive, report["version"])["verified"], "expiry handoff failed")
    c.drain.unlink()
    c.cfg["version"] += 1
    end = int(time.time()) + 4
    c.cfg["callers"][0]["expires_unix"] = end
    c.start(stack)
    check(c.call("Mac", task, [200]) == final, "restart repeated work")
    second = secrets.token_hex(16)
    c.hold.touch()
    scope = c.call("Mac", second, [202], deadline=now() + 100_000)
    check(scope["deadline_ms"] == end * 1000, "work outlived the caller")
    wait_for("authorization expires", lambda: expired(second), 7)
    c.hold.unlink()
    c.call("Mac", second, [403])
    check(not list(c.spool.glob("*.html")), "artifact after authorization ended")
    # An existing completed receipt from before the protocol gained a cutoff
    # can be fetched after restart. A duplicate never reassembles it.
    legacy = secrets.token_hex(16)
    c.call("Other", legacy, [202])
    done = c.completed(legacy)
    stop(c.proc)
    done.pop("deadline_ms")
    (c.spool / (legacy + ".json")).write_text(json.dumps(done))
    c.start(stack)
    check(c.call("Other", legacy, [200], deadline=None) == done, "old receipt replay")
    print(
        "preview cutoffs, six simultaneous submissions, expiry receipts and restart passed", task, admitted
    )


if __name__ == "__main__":
    with ExitStack() as stack:
        run(stack, Path(stack.enter_context(tempfile.TemporaryDirectory())))
