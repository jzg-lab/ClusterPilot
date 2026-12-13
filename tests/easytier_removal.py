"""Rotate four active members and an idle member in one isolated network while independent work continues.

The fixture is strictly loopback and uses the opt-in lab-tasks Rust build.
Measured budgets are for this synthetic local test alone.
"""
import argparse
from contextlib import ExitStack
import json
import math
from pathlib import Path
import secrets
import tempfile
import time

from easytier_lab import Lab, check, stop, wait_for

PAIRS = (("Mac", "C"), ("D", "B"))
PERIOD = .2
MAX_GAP = 1.25
MAX_P95 = .6
MAX_TASK_TIME = 8


def direct(mesh, pair):
    def sees(src, dst):
        return any(p["ipv4"] == mesh.ip[dst] and p["cost"] == "p2p"
                   for p in mesh.ask(src, "peer"))
    return sees(pair.origin, pair.dest) and sees(pair.dest, pair.origin)


def start_pairs(stack, directory, idle):
    mesh = Lab(stack, directory)
    pairs = []
    for source, target in PAIRS:
        folder = directory / source
        folder.mkdir()
        pair = Lab(stack, folder)
        pair.local, pair.forward, pair.target = (mesh.port() for _ in range(3))
        pair.launch_apps(task_mode=True, origin=source, dest=target)
        mesh.forwards[source] = (pair.forward, target, pair.target)
        mesh.listening[target] = pair.target
        pairs.append(pair)
    joined = []
    for name in ("B", "D", "C", "Mac"):
        mesh.start(name, joined)
        joined.append(name)
    if idle:
        mesh.start("Peer", ["B", "D"])
        wait_for("idle member joined", lambda: all(any(p["ipv4"] == mesh.ip[x] for p in mesh.ask("Peer", "peer"))
                                                   for x in ("B", "D")))
    for pair in pairs:
        wait_for(pair.origin + " direct path", lambda: direct(mesh, pair))
        wait_for(pair.origin + " first result", lambda: pair.query().get("sampled_at"))
    return mesh, pairs


def ready_session(pair, stack):
    # Check both fresh TLS paths *before* either timed job exists. A pooled
    # read succeeding is insufficient evidence that a new stream is ready.
    def connect():
        conn = pair.task_connection(pair.forward)
        try:
            conn.connect()
        except Exception:
            conn.close()
            raise
        stack.callback(conn.close)
        return conn

    return wait_for(pair.origin + " new TLS session", connect, 20)


def submit(pair, prepared=None):
    task = secrets.token_hex(16)
    reply = pair.task(pair.forward, pair.mac_service, "POST", task, 202, prepared=prepared)
    check(reply["task_id"] == task and reply["state"] == "accepted", "no initial receipt")
    return reply


def read_local(pair, receipt):
    result = pair.task(pair.target, pair.watch_service, "GET", receipt["task_id"], 200)
    check(result["accepted_unix_ms"] == receipt["accepted_unix_ms"]
          and result["task_id"] == receipt["task_id"]
          and result["source"] == pair.origin, "receipt changed")
    return result


def check_done(pair, receipt):
    result = read_local(pair, receipt)
    check(result["state"] == "done" and result["result"] == 91 and result["steps"] == 6,
          "missing result")
    check(0 < result["finished_unix_ms"] - result["accepted_unix_ms"] < MAX_TASK_TIME * 1000,
          "task missed its local deadline")
    return result


def check_journals(pair, samples):
    for name in ("go.jsonl", "rust.jsonl"):
        rows = [json.loads(line) for line in (pair.directory / name).read_text().splitlines()]
        for request_id, sample in samples.items():
            found = [row for row in rows if row["request_id"] == request_id]
            check(len(found) == 1 and found[0]["result"] == "ok"
                  and found[0]["sampled_at"] == sample["sampled_at"]
                  and found[0]["hostname"] == sample["hostname"]
                  and found[0]["agent"] == "build"
                  and found[0]["source"] == pair.origin and found[0]["node"] == pair.dest,
                  name + " mismatch on " + request_id)


def run_case(victim, planned):
    with ExitStack() as stack:
        root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        idle = victim == "Peer"
        mesh, pairs = start_pairs(stack, root, idle)
        affected, control = sorted(pairs, key=lambda pair: victim not in (pair.origin, pair.dest))
        target = victim == affected.dest
        label = "planned" if planned else "sudden"
        print(label, victim, "control", control.origin, "->", control.dest, flush=True)
        with ExitStack() as held:
            sessions = {pair: ready_session(pair, held) for pair in (affected, control)}
            check(all(direct(mesh, pair) for pair in pairs), "lost baseline direct paths")
            # Exactly one POST per new job. Never retry a send on timeout.
            jobs = {pair: submit(pair, sessions[pair]) for pair in (affected, control)}
        marker = affected.directory / "receipts" / ".drain"
        if planned and target:
            marker.touch()
            refused = affected.task(affected.forward, affected.mac_service, "POST", secrets.token_hex(16), 503)
            check(refused.get("error") == "draining", "draining node accepted new work")
            receipt = jobs[affected]
            retry = affected.task(affected.forward, affected.mac_service, "POST", receipt["task_id"], 200)
            check(retry["accepted_unix_ms"] == receipt["accepted_unix_ms"], "drain duplicated task")
        samples, elapsed, returned = {}, [], []
        cut = None
        started = time.monotonic()
        # Keep a peer-independent job in progress at the instant of removal
        # even when the selected target first finishes its own work.
        extra = None
        while time.monotonic() - started < MAX_TASK_TIME:
            before = time.monotonic()
            reply = control.query()
            returned.append(time.monotonic())
            elapsed.append(returned[-1] - before)
            check(reply.get("hostname") and reply.get("node") == control.dest
                  and reply.get("sampled_at") and reply["request_id"] not in samples,
                  "failed or repeated control request: " + str(reply.get("request_id")))
            samples[reply["request_id"]] = reply
            if cut is None and len(samples) >= 6:
                if planned and target:
                    if extra is None:
                        extra = submit(control)
                    if read_local(affected, jobs[affected])["state"] != "done":
                        time.sleep(PERIOD)
                        continue
                    check_done(affected, jobs[affected])
                running = read_local(control, extra or jobs[control])
                check(running["state"] == "running", "control task was not running during exit")
                departing = [mesh.procs[victim]]
                if not idle:
                    departing.insert(0, affected.procs["rust" if target else "go"])
                cut_at = int(time.time() * 1000)
                for proc in departing:
                    if planned:
                        stop(proc)
                    else:
                        proc.kill()
                        proc.wait(timeout=3)
                check(all(p.poll() is not None for p in departing), "selected member still running")
                cut = len(samples)
                check(direct(mesh, control), "unrelated route changed")
                check(read_local(control, extra or jobs[control])["state"] == "running",
                      "no task in progress after exit")
            if cut is not None and len(samples) >= cut + 6:
                if read_local(control, extra or jobs[control])["state"] == "done":
                    break
            time.sleep(max(.0, PERIOD - (time.monotonic() - before)))
        check(cut and len(samples) >= cut + 6, "too few samples after exit")
        check_done(control, jobs[control])
        if extra:
            check_done(control, extra)
        if target and not planned:
            affected.spawn("rust", [affected.rust_bin, affected.node_config])
            result = wait_for("check interrupted job", lambda: read_local(affected, jobs[affected]), 6)
            check(result["state"] == "interrupted" and result["result"] is None,
                  "lost execution was silently retried or declared done")
            retry = affected.task(affected.target, affected.mac_service, "POST", result["task_id"], 200)
            check(retry == result, "old submission restarted interrupted work")
        elif not target:
            check_done(affected, jobs[affected])
            if idle:
                check(direct(mesh, affected) and affected.query().get("sampled_at"),
                      "idle exit affected the second active pair")
        for pair in pairs:
            actual = {path.stem for path in (pair.directory / "receipts").glob("*.json")}
            expected = {jobs[pair]["task_id"]}
            if pair is control and extra:
                expected.add(extra["task_id"])
            check(actual == expected, "unexpected receipt count")
        check_journals(control, samples)
        longest = max(b - a for a, b in zip(returned, returned[1:]))
        p95 = sorted(elapsed)[math.ceil(.95 * len(elapsed)) - 1]
        print(label, victim, "control result", (extra or jobs[control])["task_id"],
              "affected", jobs[affected]["task_id"], "first after exit", list(samples)[cut],
              "cut_ms", cut_at, "baseline", cut, "after", len(samples) - cut,
              f"ok={len(samples)} errors=0 p95={p95*1000:.1f}ms max_gap={longest*1000:.1f}ms",
              flush=True)
        check(longest <= MAX_GAP and p95 <= MAX_P95, "control exceeded local time budget")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--member", choices=("Mac", "C", "D", "B", "Peer"))
    args = parser.parse_args()
    for member in ([args.member] if args.member else ("Mac", "C", "B", "D", "Peer")):
        for graceful in (True, False):
            run_case(member, graceful)
