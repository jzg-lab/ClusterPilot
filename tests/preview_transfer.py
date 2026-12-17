"""M4. Two real, opt-in Rust providers on loopback, temporary grants and data."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import hashlib
import json
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time

from easytier_lab import ROOT, check, stop, wait_for
from preview_handoff import Provider


def invoke(p, operation, deny=False, **fields):
    raw = json.dumps(dict(operation=operation, **fields)).encode()
    r = subprocess.run([p.binary, "preview-transfer", "control"], cwd=p.path, input=raw,
                       timeout=12, capture_output=True)
    if r.returncode and not deny:
        print("transfer control failed", r.returncode, r.stderr.decode(errors="replace")[:180], flush=True)
    check((r.returncode != 0) == deny and (not deny or not r.stdout), f"{p.name} unexpected {operation}")
    if not deny:
        return json.loads(r.stdout)


def observation(p):
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(4)
        sock.connect(str(p.path / "private/inventory.sock"))
        with sock.makefile("rb") as f:
            return json.load(f)


def initialize(p):
    stop(p.proc)
    for name in ("private", "archive"):
        (p.path / name).mkdir(mode=0o700)
    return subprocess.check_output(
        [p.binary, "preview-transfer-init", "control", "out"], cwd=p.path, text=True, timeout=5
    ).strip()


def connect(p, stack, pin, binding="2" * 64):
    p.cfg["preview"]["inventory"] = dict(directory="private", archive="archive", catalog=binding,
                                          source="Mac", agent="project")
    p.cfg["preview"]["transfer"] = {"directory": "control", "from": "C", "to": "B",
                                     "peer_public": pin, "reviewer": "Watch",
                                     "review_agent": "project"}
    p.cfg["callers"][1]["preview_read"] = True
    p.cfg["version"] += 1
    p.start(stack)
    check(invoke(p, "status")["statement"]["stage"] == "open", "unexpected startup")


def pair(stack, base, revision):
    nodes = [Provider(stack, base, name, revision) for name in ("C", "B")]
    pins = {p.name: initialize(p) for p in nodes}
    for p, peer in zip(nodes, reversed(nodes)):
        connect(p, stack, pins[peer.name])
        invoke(p, "status", deny=True, unrelated=True)
        invoke(p, "status", deny=True, padding="x" * 8192)
    return nodes


def blocked(p, config=None):
    path = p.path / "reject.json"
    path.write_text(json.dumps(config or p.cfg))
    result = subprocess.run([p.binary, path.name], cwd=p.path, capture_output=True, timeout=4)
    check(result.returncode != 0, "unsafe restart accepted")


def new_id():
    return secrets.token_hex(16)


def expired(c):
    task = new_id()
    c.hold.touch()
    c.call("Mac", task, [202], deadline=int(time.time() * 1000) + 800)

    def final():
        r = c.call("Watch", task, [200], get=True)
        return r if r["state"] == "expired" else None

    r = wait_for("expired", final, 5)
    c.hold.unlink()
    return task, r


def restart(p, stack, submit=None, review=None):
    stop(p.proc)
    if submit is not None:
        p.cfg["callers"][0]["preview_submit"] = submit
    if review is not None:
        p.cfg["callers"][2]["preview_read"] = review
    if submit is not None or review is not None:
        p.cfg["version"] += 1
    p.start(stack)


def run(base, stack):
    revision = subprocess.check_output(
        ["node", "ui/build.mjs", "--prepare", base / "input.json"], text=True, cwd=ROOT
    ).strip()
    c, b = pair(stack, base, revision)
    negative, timeout = expired(c)
    task = new_id()
    c.hold.touch()
    first = c.call("Mac", task, [202])
    b.call("Mac", task, [503])
    check(observation(b)["freeSlots"] == 0, "standby double-counted")
    plan = dict(generation=1, change=new_id())
    invoke(b, "drain", deny=True, **plan)
    invoke(c, "drain", deny=True, **dict(plan, generation=2))
    drained = invoke(c, "drain", **plan)
    check(drained == invoke(c, "drain", **plan), "drain retry changed the decision")
    check(observation(c)["accepted"] == [task], "accepted task missing")
    invoke(c, "offer", deny=True, **plan)
    c.call("Mac", new_id(), [503])
    c.hold.unlink()
    result = c.completed(task)
    data = c.call("Watch", task, [200], download=True)
    check(first["accepted_request_id"] == result["accepted_request_id"] and
          hashlib.sha256(data).hexdigest() == result["sha256"], "bad initial result")
    offer = invoke(c, "offer", **plan)
    check(set(offer["statement"]["receipts"]) == {task, negative}, "negative receipt missing")
    invoke(b, "reserve", proof=offer, deny=True)
    archive = b.path / "archive"
    art = archive / (task + ".html")
    rid = archive / (task + ".json")
    delivery = invoke(c, "export", task=task, **plan)
    invoke(c, "export", task=new_id(), deny=True, **plan)
    invoke(b, deny=True, **dict(delivery, artifact="eA=="))
    invoke(b, deny=True, **dict(delivery, receipt=dict(delivery["receipt"], task_id=new_id())))
    check(not list(archive.iterdir()), "changed copy installed")
    for _ in range(2):
        staged = invoke(b, **delivery)
        check(staged["statement"]["stage"] == "staged", "missing copy confirmation")
    invoke(b, "reserve", proof=offer, deny=True)
    invoke(b, **invoke(c, "export", task=negative, **plan))
    art.write_bytes(b"truncated")
    invoke(b, deny=True, **delivery)
    check(art.read_bytes() == b"truncated", "conflicting object replaced")
    invoke(b, "reserve", proof=offer, deny=True)
    art.write_bytes(data)
    rid.write_text(json.dumps(dict(result, accepted_request_id=new_id())))
    invoke(b, "reserve", proof=offer, deny=True)
    rid.write_text(json.dumps(result))
    invoke(b, "reserve", proof=dict(offer, statement=dict(offer["statement"], generation=2)), deny=True)
    other = new_id()
    b.hold.touch()
    b.call("Other", other, [202])
    invoke(b, "reserve", proof=offer, deny=True)
    b.hold.unlink()
    b.completed(other)
    restart(b, stack, submit=False)
    invoke(b, "reserve", proof=offer, deny=True)
    restart(b, stack, submit=True)
    hold = invoke(b, "reserve", proof=offer)
    check(observation(b)["draining"], "reservation invisible")
    b.call("Other", new_id(), [503])
    cancel = invoke(c, "cancel", **plan)
    invoke(c, "retire", proof=hold, deny=True)
    invoke(b, "release", proof=cancel)
    invoke(b, "reserve", proof=offer, deny=True)
    check(c.call("Watch", task, [200], download=True) == data and observation(c)["freeSlots"] == 1,
          "cancel lost original result or capacity")
    print("M4 cancellation, busy, missing copies, expired work and revoked approval checked", flush=True)

    plan = dict(generation=2, change=new_id())
    invoke(c, "drain", **plan)
    restart(c, stack)
    c.call("Mac", new_id(), [503])
    second = invoke(c, "offer", **plan)
    reservation = invoke(b, "reserve", proof=second)
    invoke(b, "release", proof=cancel, deny=True)
    invoke(c, "retire", proof=hold, deny=True)
    invoke(b, "activate", proof=second, deny=True)
    restart(b, stack)
    check(invoke(b, "status") == reservation, "status must not renew the reservation")
    art.write_bytes(b"incomplete")
    invoke(b, "refresh", deny=True, **plan)
    art.write_bytes(data)
    before = (c.spool / ".handoff").read_bytes()
    sealed = invoke(c, "retire", proof=invoke(b, "refresh", **plan))
    stop(c.proc)
    # Emulate a crash after syncing the final event but before the spool marker.
    marker = c.spool / ".handoff"
    marker.write_bytes(before)
    c.start(stack)
    check(invoke(c, "status") == sealed and marker.read_bytes() != before, "retirement lost on recovery")
    invoke(c, "cancel", deny=True, **plan)
    c.call("Watch", task, [403], get=True)
    c.call("Mac", task, [403])
    c.call("Other", new_id(), [403])
    check("preview-build" not in observation(c)["verified"], "retired provider still advertised")
    stop(c.proc)
    b.call("Mac", task, [503])
    b.call("Watch", task, [404], get=True)
    b.call("Other", other, [200], get=True)
    # The reserved slot covers the whole worker, including other submitters.
    # Existing jobs stay readable but nobody can reuse an incoming task ID.
    b.call("Other", new_id(), [503])
    b.call("Other", task, [503])
    check(not (b.spool / (task + ".json")).exists(), "reserved task re-admitted")
    art.write_bytes(b"changed after reservation")
    invoke(b, "activate", deny=True, proof=sealed)
    art.write_bytes(data)
    restart(b, stack, submit=False)
    invoke(b, "activate", deny=True, proof=sealed)
    restart(b, stack, submit=True)
    print("M4 holding the reservation through a lost acknowledgement and proof expiry", flush=True)
    cutoff = sealed["statement"]["at_ms"] + 30_050
    time.sleep(max(0, cutoff / 1000 - time.time()))
    invoke(b, "activate", deny=True, proof=sealed)
    check(invoke(b, "status") == reservation, "timeout released the reservation")
    c.start(stack)
    sealed = invoke(c, "refresh", **plan)
    stop(c.proc)
    # Let the receiver apply the decision, but lose its reply. Query the
    # original decision before considering any action on the task.
    with socket.socket(socket.AF_UNIX) as lost:
        lost.settimeout(4)
        lost.connect(str(b.path / "control/transfer.sock"))
        lost.sendall(json.dumps(dict(operation="activate", proof=sealed)).encode())
        lost.shutdown(socket.SHUT_WR)
    activated = invoke(b, "status")
    check(activated["statement"]["stage"] == "active"
          and activated["statement"]["change"] == plan["change"],
          "lost receipt was not resolved by decision ID")
    check(invoke(b, "activate", proof=sealed) == activated, "activation was not idempotent")
    restart(b, stack)
    check(invoke(b, "status") == activated and observation(b)["freeSlots"] == 1, "bad active provider")
    check(b.call("Mac", task, [200], deadline=None) == result and b.completed(task) == result, "replayed")
    restart(b, stack, review=False)
    without_reader = observation(b)
    check("preview-build" not in without_reader["verified"] and without_reader["freeSlots"] == 0,
          "withdrawn reviewer still counted for handoff")
    b.call("Watch", task, [403], get=True)
    restart(b, stack, review=True)
    check(observation(b)["freeSlots"] == 1, "verified capacity did not return")
    check(b.call("Watch", task, [200], download=True) == data, "bad archive")
    check(b.call("Mac", negative, [200]) == timeout, "expired task replayed")
    b.call("Other", task, [403], get=True)
    b.call("Other", task, [409])
    rid.unlink()
    restart(b, stack)
    b.call("Mac", task, [503])
    b.call("Watch", task, [503], get=True)
    b.call("Other", task, [503])
    check(invoke(b, "status") == activated, "restart lost the archived identity")
    check(not (b.spool / (task + ".json")).exists(), "missing archive caused a new job")
    rid.write_text(json.dumps(result))
    accepted = new_id()
    with ThreadPoolExecutor(max_workers=6) as pool:
        jobs = list(pool.map(lambda _: b.call("Mac", accepted, [200, 202]), range(6)))
    final = b.completed(accepted)
    check(len({j["accepted_request_id"] for j in [*jobs, final]}) == 1, "double admission")
    check(final["sha256"] == result["sha256"], "wrong replacement version")
    for p, ids in ((b, [accepted, other]), (c, [task, negative])):
        rows = [json.loads(row) for row in (p.path / "events.jsonl").read_text().splitlines()]
        checked = [r["task_id"] for r in rows if r.get("result") == "admission_checked"]
        check(sorted(checked) == sorted(ids), "admission count mismatch")
    # Refuse rollback of either store alone, changed bindings, damaged history or disabled controls.
    latest = sorted((c.path / "control").glob("*.event"))[-1]
    raw = latest.read_bytes()
    latest.unlink()
    blocked(c)
    latest.write_bytes(raw)
    old = c.path / "control/00000001.event"
    saved = old.read_bytes()
    old.write_bytes(raw)
    blocked(c)
    old.write_bytes(saved)
    cfg = json.loads(json.dumps(c.cfg))
    cfg["preview"]["inventory"]["catalog"] = "3" * 64
    blocked(c, cfg)
    del cfg["preview"]["transfer"]
    blocked(c, cfg)
    c.start(stack)
    c.call("Mac", accepted, [403])
    check(b.completed(accepted) == final, "returning origin affected receiver")
    print("M4 generation", plan["generation"], "change", plan["change"],
          "transferred", task, result["accepted_request_id"], "negative", negative,
          "replacement", accepted, final["accepted_request_id"], "artifact", final["sha256"][:16],
          "expiry, resume, cold restarts and stale state checked", flush=True)


if __name__ == "__main__":
    with ExitStack() as stack:
        run(Path(stack.enter_context(tempfile.TemporaryDirectory(dir="/tmp"))), stack)
