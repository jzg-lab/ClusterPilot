"""Replace the publisher and then the only relay in an isolated local deployment.

All endpoints are assigned by Lab on loopback. No TUN, system configuration,
administrator service or production identity is involved. The new publisher
is explicitly prepared before the simulated loss of management.
"""
from contextlib import ExitStack
import json
from pathlib import Path
import secrets
import subprocess
import tempfile
import time

from easytier_lab import Lab, LOOP, check, stop, wait_for
from easytier_membership import Publication
from easytier_removal import check_journals
from easytier_shared import shared

BUDGET = 45


def trial(stack, root):
    names = tuple("n" + secrets.token_hex(4) for _ in range(7))
    check(len(set(names)) == len(names), "duplicate trial ID")
    signer, first, second, old, new, source, dest = names
    members = (source, dest)
    lab = Lab(stack, root, nodes=sorted(names), origin=source, dest=dest)
    authority = Publication(lab, members, issuer=signer)
    signed, _ = authority.publish(1, members, ttl=480)
    for host in (first, second):
        authority.call("init", root / host, lab.network, host, authority.signer / "public.key", signed)
    stop(lab.procs[signer])
    (authority.signer / "signer.pk8").unlink()
    (root / (signer + "-lab-credentials.json")).unlink()
    lab.launch_apps(discard_idle=True)
    apps = {role: lab.procs[role] for role in ("go", "rust")}
    samples = {}

    def publisher(host, via):
        authority.call("check", root / host)
        lab.start(host, [via], outbound_only=True, member_file=root / host / "members.json")
        check(authority.observe(host)["version"] == 1, "wrong signed generation")

    def start_clients(via):
        for host in members:
            lab.start(host, [via], credential=authority.credentials[host], outbound_only=True)

    def read(phase, via, started):
        item = lab.verify(phase, "PublicServer_" + via, BUDGET)
        duration = time.monotonic() - started
        check(duration <= BUDGET, "missed recovery deadline")
        check(lab.procs[signer].poll() is not None and all(p.poll() is None for p in apps.values()),
              "issuer returned or application restarted")
        check(not lab.ask(via, "credential", "list")["credentials"], "forwarder got a member list")
        check(item["request_id"] not in samples and item["sampled_at"] not in
              {r["sampled_at"] for r in samples.values()}, "stale or duplicate result")
        samples[item["request_id"]] = item
        print(phase, "elapsed_ms", round(duration * 1000), flush=True)
        return item

    def active(host):
        return {row["url"]["url"] for row in lab.ask(host, "connector", "list") if row["status"] == 0}

    shared(lab, old)
    publisher(first, old)
    start_clients(old)
    read("original", old, time.monotonic())

    # Change just one role. First prove new admission with the old relay.
    publisher(second, old)
    wait_for("new publisher connected", lambda: active(second) == {lab.url[old]}, 20)
    start = time.monotonic()
    stop(lab.procs[first])
    for host in members:
        stop(lab.procs[host])
    start_clients(old)
    read("new publisher with cold members", old, start)
    check(lab.procs[first].poll() is not None, "old publisher still present")

    # Introduce a different forwarding host and port after startup. Retain
    # both connectors until both members and the publisher have the new one.
    shared(lab, new)
    hosts = (second, *members)
    for host in hosts:
        subprocess.run([lab.cli, "-p", f"{LOOP}:{lab.rpc[host]}", "connector", "add", lab.url[new]],
                       check=True, timeout=5, capture_output=True)
    wait_for("two live contacts", lambda: all(active(h) == {lab.url[old], lab.url[new]} for h in hosts), 25)
    start = time.monotonic()
    stop(lab.procs[old])
    read("new forwarding host", new, start)

    # Cold start using only the replacement. Runtime connector changes do
    # not count as durable configuration. Restart with an explicit local list.
    start = time.monotonic()
    for host in hosts:
        stop(lab.procs[host])
    publisher(second, new)
    start_clients(new)
    read("new roles only", new, start)
    shared(lab, old)
    last = read("former address returns", new, time.monotonic())
    for host in hosts:
        rows = lab.ask(host, "connector", "list")
        check([row["url"]["url"] for row in rows] == [lab.url[new]], "old contact reclaimed a role")

    # The old listener is still there, but is not in the current list.
    stop(lab.procs[new])
    wait_for("no approved route", lambda: lab.paths() == (None, None), BUDGET)
    failed = lab.query()
    check(failed.get("error") == "unreachable" and failed.get("last_success_at") == last["sampled_at"]
          and "hostname" not in failed and not failed.get("sampled_at"), "stale value served as new")
    print("no approved route", failed["request_id"], flush=True)
    start = time.monotonic()
    shared(lab, new)
    read("approved relay restored", new, start)
    check_journals(lab, samples)
    attempts = list(map(json.loads, (root / "go.jsonl").read_text().splitlines()))
    results = list(map(json.loads, (root / "rust.jsonl").read_text().splitlines()))
    check(len(attempts) == len(samples) + 1 and len(results) == len(samples)
          and not any(r["request_id"] == failed["request_id"] for r in results),
          "unexpected retry or execution after total loss")
    print("role replacement verified", len(samples), "new samples and one expected failure", flush=True)


if __name__ == "__main__":
    with ExitStack() as stack:
        trial(stack, Path(stack.enter_context(tempfile.TemporaryDirectory())))
