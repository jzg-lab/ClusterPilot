"""Replace a contact while a second pair joins and works on the surviving path.

All IDs, ports and identities are disposable. No test host has a production
name. Members are enrolled before the signer goes away, including late arrivals.
"""
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from pathlib import Path
import argparse
import json
import math
import os
import secrets
import subprocess
import tempfile
import threading
import time

from easytier_lab import ROOT, Lab, check, stop, wait_for
from easytier_membership import Publication
from easytier_removal import check_journals, MAX_GAP, MAX_P95
from easytier_shared import shared

RECOVERY = 45


def report_timing(label, samples, latencies, returns):
    gap = max(b - a for a, b in zip(returns, returns[1:]))
    p95 = sorted(latencies)[math.ceil(.95 * len(latencies)) - 1]
    print(label, len(samples), f"p95={p95*1000:.1f}ms gap={gap*1000:.1f}ms",
          "last", list(samples)[-1], flush=True)
    check(gap <= MAX_GAP and p95 <= MAX_P95, "unrelated reads outside the local budget")


def verify_owner_approval(network, ids):
    # Use the real comparison handlers with a disposable owner and four
    # device copies. Do not exchange any keys with the EasyTier signer.
    env = dict(os.environ, CP_ROSTER_LAB=json.dumps(dict(network=network, ids=ids)))
    run = subprocess.run(["go", "test", "-count=1", "-v", "-run", "^TestRosterJoinCohort$", "."],
                         cwd=ROOT / "deploy/web", env=env, text=True, capture_output=True, timeout=60)
    prefix = f"cohort confirmed {network} {ids[6]} {ids[7]} "
    rows = [line.partition(prefix)[2] for line in run.stdout.splitlines() if prefix in line]
    check(run.returncode == 0 and len(rows) == 1 and len(rows[0]) == 64,
          "could not verify approved cohort and four device receipts")
    print(prefix + rows[0][:16], flush=True)


def verify_service_grant(control):
    # The late devices already have a route and an application identity.
    # Withhold the one allowed action until the target has recorded a denial.
    denied = control.query()
    check(denied.get("error") == "forbidden" and not denied.get("sampled_at")
          and "hostname" not in denied, "network enrollment granted a service")
    for name in ("go.jsonl", "rust.jsonl"):
        rows = [json.loads(row) for row in (control.directory / name).read_text().splitlines()]
        matching = [row for row in rows if row["request_id"] == denied["request_id"]]
        check(len(matching) == 1 and matching[0]["result"] == "forbidden"
              and matching[0]["source"] == control.origin and matching[0]["node"] == control.dest
              and not matching[0].get("sampled_at"), "missing independent service denial")
    config = Path(control.node_config)
    node = json.loads(config.read_text())
    check(node["callers"][0]["read_hostname"] is False, "unexpected grant")
    node["version"] += 1
    node["callers"][0]["read_hostname"] = True
    stop(control.procs["rust"])
    config.write_text(json.dumps(node))
    control.spawn("rust", [control.rust_bin, control.node_config])

    def listening():
        connection = control.task_connection(control.target)
        try:
            connection.connect()
            return True
        finally:
            connection.close()

    wait_for("target TLS listener after service grant", listening, 8)
    received = control.query()
    check(received.get("sampled_at"), "first read after service grant failed")
    check(received["request_id"] != denied["request_id"], "denied request was reused")
    check_journals(control, {received["request_id"]: received})
    print("service denied", denied["request_id"], "then granted", received["request_id"], flush=True)


def trial(stack, directory, discard_idle, live=False, owner=False):
    check(not owner or live, "owner approval requires live enrollment")
    ids = tuple("n" + secrets.token_hex(4) for _ in range(8))
    check(len(set(ids)) == len(ids), "duplicate trial ID")
    issuer, primary, relay, publisher, caller, target, late, other = ids
    members = (caller, target, late, other)
    # Shuffle address assignment independently of the order in which roles start.
    lab = Lab(stack, directory, nodes=sorted(ids), origin=caller, dest=target)
    path = directory / "control"
    path.mkdir()
    control = Lab(stack, path, nodes=(late, other), origin=late, dest=other)
    control.local, control.forward, control.target = (lab.port() for _ in range(3))
    lab.forwards[late] = (control.forward, other, control.target)
    lab.listening[other] = control.target

    first = (caller, target) if live else members
    approval = Publication(lab, first, issuer=issuer)
    signed, _ = approval.publish(1, first, ttl=480)
    for host in (primary, publisher):
        approval.call("init", directory / host, lab.network, host, approval.signer / "public.key", signed)

    def signer_offline():
        stop(lab.procs[issuer])
        (approval.signer / "signer.pk8").unlink()
        (directory / (issuer + "-lab-credentials.json")).unlink()

    if not live:
        signer_offline()
    lab.launch_apps(discard_idle=discard_idle)

    def join(node, contacts):
        lab.start(node, contacts, credential=approval.credentials[node], outbound_only=True)

    def linked(node, contact):
        return any(r["url"]["url"] == lab.url[contact] and r["status"] == 0
                   for r in lab.ask(node, "connector", "list"))

    def publish(host, contacts, generation=1):
        approval.call("check", directory / host)
        lab.start(host, contacts, member_file=directory / host / "members.json",
                  outbound_only=host == publisher)
        check(approval.observe(host)["version"] == generation, "publisher on unexpected generation")

    publish(primary, [])
    for name in (caller, target):
        join(name, [primary, relay])
    before = lab.verify("original contact", primary)

    def add_pair():
        if live:
            check(set(approval.public) == set(first), "late arrivals were already approved")
            if owner:
                verify_owner_approval(lab.network, ids)
            approval.enroll((late, other))
            update, _ = approval.publish(2, members, ttl=480)
            for _ in range(2):
                approval.call("apply", directory / publisher, update)
            approval.call("apply", directory / publisher, signed, fail=True)
        # Give the new pair its own synthetic service. Enrollment by itself
        # does not configure access to the first target.
        control.launch_apps(allow_hostname=not owner)
        shared(lab, relay)
        publish(publisher, [relay], 2 if live else 1)
        wait_for("standby ready", lambda: all(linked(n, relay) for n in (caller, target, publisher)), 35)
        # Neither late member has the original contact configured.
        for name in (late, other):
            join(name, [relay])
        if owner:
            def routed():
                return all(any(r["hostname"] == dest and r["next_hop_hostname"] == "PublicServer_" + relay
                               for r in lab.ask(src, "route")) for src, dest in ((late, other), (other, late)))
            wait_for("new members confirmed both paths", routed, 30)
            verify_service_grant(control)
        else:
            wait_for("control pair on relay", lambda: control.query().get("sampled_at"), 30)
        if live:
            approval.review({primary: "behind", publisher: "match"},
                            {host: approval.observe(host) for host in (primary, publisher)})
            signer_offline()
            return update

    during_join = {}
    if live:
        originals = {n: lab.procs[n] for n in (caller, target, "go", "rust")}
        join_latencies, join_returns = [], []
        with ThreadPoolExecutor(max_workers=1) as pool:
            pending = pool.submit(add_pair)
            while not pending.done() or len(during_join) < 3:
                start = time.monotonic()
                item = lab.query()
                join_returns.append(time.monotonic())
                join_latencies.append(join_returns[-1] - start)
                check(item.get("sampled_at") and item["request_id"] not in during_join,
                      "existing read failed during enrollment")
                during_join[item["request_id"]] = item
                time.sleep(.2)
            updated = pending.result()
        check(all(p is lab.procs[n] and p.poll() is None for n, p in originals.items()),
              "a retained member restarted")
        check_journals(lab, during_join)
        report_timing("retained reads during enrollment", during_join, join_latencies, join_returns)
    else:
        add_pair()
    hop = "PublicServer_" + relay

    def independent():
        for source, dest in ((late, other), (other, late)):
            check(not linked(source, primary) and linked(source, relay), "wrong control connector")
            check(any(row["hostname"] == dest and row["next_hop_hostname"] == hop
                      for row in lab.ask(source, "route")), "wrong control path")

    independent()
    # Use a fresh read, never just a healthy connector, as the baseline.
    baseline = lab.verify("after late join", primary)
    samples, failures = {}, []
    latencies, returns = [], []
    done, ready = threading.Event(), threading.Event()

    def read_control():
        try:
            while not done.is_set():
                started = time.monotonic()
                reply = control.query()
                returns.append(time.monotonic())
                latencies.append(returns[-1] - started)
                rid = reply["request_id"]
                check(reply.get("sampled_at") and "hostname" in reply and rid not in samples,
                      "control failed or reused a request")
                samples[rid] = reply
                ready.set()
                done.wait(.2)
        except Exception as error:
            failures.append(error)
            ready.set()

    thread = threading.Thread(target=read_control)
    thread.start()
    timings = []
    reads = [before, baseline]
    try:
        check(ready.wait(10) and not failures, "no control baseline")
        for stage, victim in (("loss of original contact", primary),
                              ("cold destination", target), ("cold source", caller)):
            start = time.monotonic()
            count = len(samples)
            stop(lab.procs[victim])
            if victim != primary:
                join(victim, [primary, relay])
            reads.append(lab.verify(stage, hop, RECOVERY))
            elapsed = time.monotonic() - start
            check(elapsed <= RECOVERY, "recovery took too long")
            timings.append(round(elapsed, 3))
            check(lab.procs[issuer].poll() is not None and lab.procs[primary].poll() is not None,
                  "original issuer or contact returned")
            check(not lab.ask(relay, "credential", "list")["credentials"], "relay became publisher")
            wait_for("independent progress", lambda: failures or len(samples) > count, 5)
            if failures:
                raise failures[0]
            independent()
    finally:
        done.set()
        thread.join()
    if failures:
        raise failures[0]
    check(len({r["request_id"] for r in reads}) == len({r["sampled_at"] for r in reads}) == len(reads),
          "not all samples are fresh")
    check_journals(lab, {r["request_id"]: r for r in reads})
    check_journals(control, samples)
    attempts = [r for r in map(json.loads, (directory / "go.jsonl").read_text().splitlines())
                if r["request_id"] not in during_join]
    missed = [r for r in attempts if r["result"] != "ok"]
    check(len({r["request_id"] for r in attempts}) == len(attempts), "duplicate caller records")
    print("discard idle", discard_idle, "recovery seconds", timings, "reads", len(reads), "of", len(attempts),
          "failures", [(r["request_id"], r.get("failure_phase")) for r in missed], flush=True)
    report_timing("unrelated reads", samples, latencies, returns)
    if discard_idle:
        check(not missed and len(attempts) == len(reads), "first read failed or hidden retry")
    if live:
        # Reconcile the lagging publisher before restarting it. The original
        # issuer remains offline. Reuse only the signed public update.
        approval.call("apply", directory / primary, updated)
        publish(primary, [], 2)
        approval.review({primary: "match", publisher: "match"},
                        {host: approval.observe(host) for host in (primary, publisher)})
        independent()
        last = control.query()
        check(last.get("sampled_at") and last["request_id"] not in samples, "late pair lost service")
        check_journals(control, {last["request_id"]: last})
        print("both publishers confirmed", last["request_id"], flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reuse-idle", action="store_true", help="compare the unchanged default")
    parser.add_argument("--live-enrollment", action="store_true", help="issue the second pair while serving")
    parser.add_argument("--owner-enrollment", action="store_true", help="verify local approval and a separate read grant")
    args = parser.parse_args()
    with ExitStack() as stack:
        trial(stack, Path(stack.enter_context(tempfile.TemporaryDirectory())), not args.reuse_idle,
              args.live_enrollment or args.owner_enrollment, args.owner_enrollment)
