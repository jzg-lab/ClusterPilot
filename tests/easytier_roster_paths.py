"""Compare signed observations on loopback. No online roster service or grants.

The fixture provisions the same signed baseline on the disposable members.
Actual approval and durable synchronization are exercised in the owner lab.
"""
from contextlib import ExitStack
from pathlib import Path
import hashlib
import json
import os
import secrets
import subprocess
import tempfile
import time

from easytier_lab import Lab, check, stop, wait_for


def encode(obj):
    return json.dumps(obj, separators=(",", ":")).encode()


def invoke(folder, *args, data=b"", fail=False):
    proc = subprocess.run([os.environ["CP_LINKS"], *args], cwd=folder, input=data,
                          capture_output=True, timeout=25)
    check((proc.returncode != 0) == fail, "local comparison " + args[0] + " " + proc.stderr.decode(errors="replace")[:240])
    if fail:
        check(not proc.stdout, "failed command emitted an observation")
    return proc.stdout


def provision(lab, owner, front, relay):
    # Never copy the operator signing identity to a member. Only ephemeral
    # public fixtures and the approved test roster are shared.
    root = lab.directory / "comparison"
    root.mkdir()
    hosts, keys = {}, {}
    for node in sorted(lab.instances):
        path = root / node
        path.mkdir()
        hosts[node] = dict(incarnation=1, kind="member", domain="isolated")
        invoke(path, "init")
        keys[node] = invoke(path, "public").decode().strip()
    roster = dict(network=lab.network,
                  deployment=dict(generation=1, controller=owner, contacts=[front, relay],
                                  admissionSource=front, publisherRelay=relay, hosts=hosts),
                  reportKeys=keys)
    signed = json.loads(invoke(root, "roster-bootstrap", data=encode(roster)))
    digest = hashlib.sha256(b"clusterpilot/comparison/roster/v1\x00" + encode(roster)).hexdigest()
    mark = dict(generation=1, digest=digest)
    for node in keys:
        path = root / node
        (path / "roster-pin.json").write_bytes((root / "roster-pin.json").read_bytes())
        (path / "roster-local.json").write_bytes(encode(dict(node=node, incarnation=1, current=signed)))
        check(digest.encode() in invoke(path, "roster-local"), "wrong test roster")

    def configure(node):
        addresses = {n: lab.ip[n] for n in keys}
        contacts = {n: lab.url[n] for n in sorted((front, relay)) if n != node}
        config = dict(roster=mark, instance=lab.instances[node], portal=lab.rpc[node],
                      addresses=addresses, relayNames={}, contacts=contacts)
        (root / node / "roster-observer.json").write_bytes(encode(config))

    return root, configure, digest


def trial(stack, directory):
    ids = tuple("h" + secrets.token_hex(5) for _ in range(6))
    owner, front, relay, _publisher, left, right = ids
    lab = Lab(stack, directory, nodes=sorted(ids), origin=left, dest=right)
    lab.forwards.clear()
    root, configure, digest = provision(lab, owner, front, relay)
    members = (left, right)
    for n in (front, *members):
        configure(n)
    lab.start(front, auto=True)

    def join(node, *, auto=True):
        lab.start(node, (front, relay), outbound_only=False, auto=auto)

    def sample(node, other):
        raw = invoke(root / node, "roster-inspect", lab.cli, other)
        check(all(item.encode() not in raw for item in
                  (*lab.ip.values(), *lab.url.values(), *lab.keys.values(), *lab.instances.values())),
              "unexpected private field in observation")
        return raw

    def compare(node, other, proof):
        row = json.loads(invoke(root / node, "roster-compare", lab.cli, other, data=proof))
        check(row["from"] == node and row["to"] == other, "wrong pair")
        return row["via"]

    def via_from(source, target):
        peer = next((row for row in lab.ask(source, "peer") if row["hostname"] == target), None)
        route = next((row for row in lab.ask(source, "route") if row["hostname"] == target), None)
        if peer is None or route is None:
            return None
        if peer["cost"] == "p2p" and route["path_len"] == 1 and route["next_hop_hostname"] == "DIRECT":
            return "direct"
        if peer["cost"] != "relay(2)" or route["path_len"] != 2:
            return None
        if route["next_hop_hostname"] in (relay, "PublicServer_" + relay):
            return relay
        if route["next_hop_hostname"] == front:
            return front
        return None

    def common_via(one, two):
        left_via, right_via = via_from(one, two), via_from(two, one)
        return left_via if left_via is not None and left_via == right_via else None

    def verify(label, one, two, via):
        started = time.monotonic()

        def both():
            p, q = sample(one, two), sample(two, one)
            if compare(one, two, q) == via and compare(two, one, p) == via:
                return q
            return None

        result = wait_for(label, both, 35)
        if via == "absent":
            check(lab.paths() == (None, None), "stale neighbor still exposes a path")
        else:
            check(common_via(one, two) == via, "route changed while comparing signed observations")
        shown = "primary" if via == front else "standby" if via == relay else via
        print(label, shown, f"{time.monotonic()-started:.2f}s", "roster", digest[:12], flush=True)
        return result

    for n in members:
        join(n)
    initial_via = wait_for("initial path", lambda: common_via(left, right), 35)
    front_path = wait_for("front-member path", lambda: common_via(front, left), 35)
    verify("mutual contact", front, left, front_path)
    before = verify("member path", left, right, initial_via)
    join(right)
    restarted_via = wait_for("same address after restart", lambda: common_via(left, right), 35)
    again = verify("same address, fresh runtime", left, right, restarted_via)
    check(json.loads(before)["observation"]["binding"] != json.loads(again)["observation"]["binding"]
          and compare(left, right, before) == "unknown", "old runtime was still current")

    # Keep the peer and contact processes up throughout the move. Neither
    # side may treat stale address information as proof for the new address.
    left_proc, front_proc = lab.procs[left], lab.procs[front]
    lab.ip[right] = "10.245.77.222"
    join(right)
    wait_for("new address route", lambda: common_via(left, right), 35)
    invoke(root / right, "roster-inspect", lab.cli, left, fail=True)
    configure(right)
    moved = sample(right, left)
    check(compare(left, right, moved) == "unknown", "stale mapping accepted new route")
    unaffected = wait_for("unrelated path during address change", lambda: common_via(front, left), 35)
    verify("unrelated path during address change", front, left, unaffected)
    configure(left)
    moved_via = wait_for("new address confirmed", lambda: common_via(left, right), 35)
    verify("new address confirmed", left, right, moved_via)
    check(all(lab.procs[n] is proc and proc.poll() is None
              for n, proc in ((left, left_proc), (front, front_proc))), "unrelated restart")

    lab.start(relay, (front,), auto=False)
    wait_for("standby member", lambda: all(
        any(r["ipv4"] == lab.ip[relay] for r in lab.ask(n, "peer")) for n in members), 35)
    stop(lab.procs[front])
    for n in members:
        join(n, auto=False)
    relay_path = lambda: common_via(left, right) == relay
    wait_for("forwarding only", relay_path, 35)
    verify("independent relay", left, right, relay)
    for n in (right, left):
        join(n, auto=False)
        wait_for("cold relay", relay_path, 35)
        verify("cold " + ("target" if n == right else "origin"), left, right, relay)
    stop(lab.procs[relay])
    wait_for("both paths absent", lambda: lab.paths() == (None, None), 35)
    verify("no route", left, right, "absent")
    print("Signed path observations passed on disposable identities. No service request.", flush=True)


if __name__ == "__main__":
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="cp-roster-paths-") as folder, ExitStack() as s:
        trial(s, Path(folder))
