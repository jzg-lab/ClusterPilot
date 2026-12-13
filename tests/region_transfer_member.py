"""Disposable M4 witness. Run by region_transfer, only on private loopback."""
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
import time

from easytier_lab import check, stop
from preview_handoff import Provider
from preview_transfer import connect, initialize, invoke, new_id, observation, restart


def receive():
    data = sys.stdin.buffer.readline(6 * 1024 * 1024)
    check(data.endswith(b"\n"), "missing or oversized frame")
    return json.loads(data)


def emit(record):
    print(json.dumps(record, separators=(",", ":")), flush=True)


def member(root, role, revision):
    with ExitStack() as stack:
        p = Provider(stack, root, role, revision)
        emit(dict(pin=initialize(p)))
        init = receive()
        if init["op"] == "close":
            emit(dict(stopped=True))
            return
        check(init["op"] == "connect", "pairing required")
        connect(p, stack, init["peer"], init["catalog"])
        emit(dict(ready=True))
        while True:
            command = receive()
            action = command["op"]
            if action == "close":
                break
            if action == "transfer":
                emit(invoke(p, **command["body"]) or {"refused": True})
            elif action == "submit":
                p.hold.touch()
                receipt = p.call("Mac", command["id"], [202])
                emit(receipt)
            elif action == "frozen":
                check(observation(p)["draining"], "drain missing")
                emit(p.call("Mac", new_id(), [503]))
            elif action == "finish":
                p.hold.unlink()
                emit(p.completed(command["id"]))
            elif action == "restart":
                restart(p, stack)
                emit(dict(restarted=True))
            elif action == "stop":
                stop(p.proc)
                emit(dict(stopped=p.proc.poll() is not None))
            elif action == "retired":
                check(p.call("Mac", command["id"], [403])["error"] == "provider_retired", "old origin active")
                emit(dict(retired=True))
            elif action == "verify":
                task = command["id"]
                receipt = p.completed(task)
                check(p.call("Mac", task, [200]) == receipt, "duplicate reran")
                data = p.call("Watch", task, [200], download=True)
                check(len(data) == receipt["size"] and hashlib.sha256(data).hexdigest() == receipt["sha256"],
                      "archive failed")
                emit(receipt)
            elif action == "audit":
                rows = [json.loads(line) for line in (p.path / "events.jsonl").read_text().splitlines()]
                emit(dict(admissions=[r["task_id"] for r in rows if r.get("result") == "admission_checked"],
                          downloads=[r["task_id"] for r in rows if r.get("result") == "downloaded"],
                          at_ms=int(time.time() * 1000)))
            else:
                raise ValueError("unsupported trial step")
    emit(dict(stopped=True))


def run(role):
    import base64
    check(role in ("B", "C"), "unknown test member")
    with tempfile.TemporaryDirectory(dir="/tmp") as directory:
        root = Path(directory)
        for name in ("clusterpilot-node", "input.json"):
            record = sys.stdin.buffer.readline(12 * 1024 * 1024)
            check(record.endswith(b"\n"), "invalid trial object")
            digest, raw = record[:-1].split(b" ", 1)
            data = base64.b64decode(raw, validate=True)
            check(hashlib.sha256(data).hexdigest().encode() == digest, "trial hash mismatch")
            (root / name).write_bytes(data)
        exe = root / "clusterpilot-node"
        exe.chmod(0o700)
        os.environ["CP_RUST_NODE"] = str(exe)
        member(root, role, digest.decode())
