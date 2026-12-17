"""Withdraw an approved read before withdrawing a disposable transport identity.

Official loopback-only EasyTier instances, no TUN. B and E each validate the
same signed change. D has no membership role. A restarts only for the signed
read decision. Probe an old member and a retained control separately.
"""

from contextlib import ExitStack
from pathlib import Path
import argparse
import copy
import json
import os
import secrets
import socket
import subprocess
import tempfile
import time

from easytier_lab import Lab, LOOP, check, wait_for, stop
from easytier_membership import Publication
from easytier_shared import shared


def records(path):
    if not path.exists():
        return []
    return [json.loads(row) for row in path.read_text().splitlines()]


def run(lab, warm=False):
    d = lab.directory
    binary = Path(os.environ["CP_CONTROLLER"]).resolve()
    lab.forwards["Peer"] = (lab.port(), "C", lab.target)
    members = ("C", "Mac", "Peer")
    issue = Publication(lab, members)
    stop(lab.procs["Watch"])
    first, _ = issue.publish(1, members, ttl=45 if warm else 240)
    second, _ = issue.publish(2, ("C", "Peer"), ttl=540)
    (issue.signer / "signer.pk8").unlink()
    lab.launch_apps()
    stop(lab.procs["rust"])
    (d / "admin-token").write_text(secrets.token_hex(32))
    (d / "admin-registration").write_text(secrets.token_hex(32))
    (d / "owner").write_text(secrets.token_hex(32))
    key = subprocess.run([binary, "read-keygen", "seed"], cwd=d, capture_output=True,
                         check=True, timeout=5).stdout.decode().strip()
    path = Path(lab.node_config)
    node = json.loads(path.read_bytes())
    node["version"] = 2
    node["callers"][0].update(read_window_key=key, require_deadline=True)
    node["callers"].extend([
        dict(source="A", agent="controller", token_file="admin-token", read_hostname=True),
        dict(source="Peer", agent="build", token_file="watch-identity", read_hostname=True,
             require_deadline=True),
    ])
    path.write_text(json.dumps(node))

    def ready(port):
        with socket.create_connection((LOOP, port), timeout=1):
            return True

    def start_target():
        lab.spawn("rust", [lab.rust_bin, lab.node_config])
        wait_for("receiver", lambda: ready(lab.target), 8)

    start_target()
    control = copy.copy(lab)
    control.local = lab.port()
    cfg = json.loads((d / "source.json").read_bytes())
    cfg.update(source="Peer", listen=f"{LOOP}:{control.local}", audit_file="peer.jsonl")
    cfg["nodes"]["C"].update(endpoint=f"https://{lab.domain}:{lab.forwards['Peer'][0]}",
                               agent_token_files={"build": "watch-identity"})
    (d / "peer.json").write_text(json.dumps(cfg))
    lab.spawn("control", [str(binary), "controller", "peer.json"])
    wait_for("control", lambda: ready(control.local), 8)

    def decide(withdraw):
        # Management channel is local, independent of the two test callers.
        endpoint = dict(endpoint=f"https://{lab.domain}:{lab.target}", private_ip=LOOP, ca_file="test-ca.pem")
        plan = dict(source="Mac", node="C", agent="build", version=2, read_hostname=True,
                    read_resources=False, withdraw=withdraw)
        config = dict(listen=f"{LOOP}:{lab.port()}", audit_file="admin.jsonl", inventory_token_file="owner",
                      read_window_seed_file="seed", read_windows=[plan], nodes={
                          "C": dict(endpoint, token_file="admin-token"),
                          "Mac": dict(endpoint, token_file="admin-registration")})
        (d / "admin.json").write_text(json.dumps(config))
        before = len(records(d / "admin.jsonl"))
        lab.spawn("A", [str(binary), "controller", "admin.json"])

        def receipt():
            check(lab.procs["A"].poll() is None, "A did not start")
            rows = records(d / "admin.jsonl")
            return rows[-1] if len(rows) > before else None

        row = wait_for("A decision", receipt, 12)
        stop(lab.procs["A"])
        check(row["result"] == "ok" and row["read_window"].get("withdraw", False) == withdraw,
              "unconfirmed management decision")
        matches = [r for r in records(d / "rust.jsonl") if r["request_id"] == row["request_id"]]
        check(len(matches) == 1 and matches[0]["result"] == "ok" and
              matches[0]["grant"]["source"] == "Mac" and
              (matches[0]["grant"]["expires_unix"] == 0) == withdraw, "target decision mismatch")
        print("withdraw" if withdraw else "grant", row["request_id"], row["at"], matches[0]["at"], flush=True)

    def contact(n, updated=False):
        root = d / n
        if not root.exists():
            issue.call("init", root, lab.network, n, issue.signer / "public.key", first)
        if updated:
            issue.call("apply", root, second)
            issue.call("apply", root, first, fail=True)
        issue.call("check", root)
        lab.start(n, ["D"] if n == "E" else [], member_file=root / "members.json", outbound_only=n == "E")
        return issue.observe(n)

    def start(n, via):
        lab.start(n, [via], credential=issue.credentials[n])

    def visible(viewer, who):
        return any(p["ipv4"] == lab.ip[who] for p in lab.ask(viewer, "peer"))

    def read(who, require=True):
        caller, file = (lab, "go.jsonl") if who == "Mac" else (control, "peer.jsonl")
        value = caller.query()
        rid = value["request_id"]
        src = [r for r in records(d / file) if r["request_id"] == rid]
        dst = [r for r in records(d / "rust.jsonl") if r["request_id"] == rid]
        check(len(src) == 1 and src[0]["source"] == who, "bad caller audit")
        if require:
            check(len(dst) == 1 and dst[0]["result"] == src[0]["result"] == "ok" and
                  dst[0]["source"] == who and "hostname" in value and
                  dst[0]["sampled_at"] == src[0]["sampled_at"] == value["sampled_at"], "bad retained read")
        else:
            check("hostname" not in value and not value.get("sampled_at") and
                  src[0]["result"] == value["error"] and not src[0].get("sampled_at"), "retired read succeeded")
            if value["error"] == "read_window_withdrawn":
                check(len(dst) == 1 and dst[0]["result"] == value["error"] and not dst[0].get("sampled_at"),
                      "denial not matched")
            else:
                check(value["error"] == "unreachable" and not dst, "unexpected result")
        return rid, src[0]["result"], src[0]["at"]

    decide(False)
    shared(lab)
    contact("B")
    contact("E")
    for n in members:
        start(n, "D" if warm else "B")
    for n in ("Peer", "Mac"):
        lab.wait_for_forward(n, "PublicServer_D" if warm else "B", lab.domain, d / "test-ca.pem")
        print("initial", n, *read(n), flush=True)
    decide(True)
    denied = read("Mac", False)
    check(denied[1] == "read_window_withdrawn", "withdrawal must reach C before mesh changes")
    print("live service withdrawal", *denied, flush=True)
    print("retained", *read("Peer"), flush=True)
    for n in ("E", "B"):
        stop(lab.procs[n])
        contact(n, True)
    issue.review({"B": "match", "E": "match"}, {n: issue.observe(n) for n in ("B", "E")})
    check(not lab.ask("D", "credential", "list")["credentials"], "relay has credentials")
    if warm:
        expiry = json.loads(first.read_bytes())["policy"]["expires_unix"]
        check(time.time() < expiry, "initial grant expired too early")
        count = visible_count = 0
        while time.time() < expiry + 2:
            read("Peer")
            count += 1
            visible_count += int(visible("C", "Mac"))
            time.sleep(.4)
        print("D warm old projection expired", count, "retained, prior sightings", visible_count,
              "current route", visible("C", "Mac"), *read("Mac", False), flush=True)
        stop(lab.procs["Mac"])
        stop(lab.procs["go"])
        lab.spawn("go", [str(binary), "controller", "source.json"])
        start("Mac", "D")
        seen = 0
        end = time.monotonic() + 20
        while time.monotonic() < end:
            read("Peer")
            count += 1
            seen += int(visible("C", "Mac") or visible("Mac", "C"))
            time.sleep(.4)
        retired = read("Mac", False)
        print("D warm retained", count, "old client restarted, sightings", seen,
              "result", *retired, flush=True)
        check(count >= 30, "insufficient control reads")
        check(lab.procs["A"].poll() is not None, "A still running")
        print("D control after old client returned", *read("Peer"), flush=True)
        print("warm transport revocation", "unconfirmed" if seen or retired[1] != "unreachable"
              else "no route observed during the sample", flush=True)
    stop(lab.procs["go"])
    stop(lab.procs["control"])
    for n in members:
        stop(lab.procs[n])
    start_target()
    for via in (() if warm else ("B", "D")):
        # Clean ephemeral transport processes, preserve the signed v2 floors,
        # original device credentials, C's withdrawal and all audit history.
        for n in (*members, "B", "E", "D"):
            stop(lab.procs[n])
        shared(lab)
        contact("B")
        contact("E")
        for n in members:
            start(n, via)
        lab.spawn("go", [str(binary), "controller", "source.json"])
        lab.spawn("control", [str(binary), "controller", "peer.json"])
        hop = "B" if via == "B" else "PublicServer_D"
        lab.wait_for_forward("Peer", hop, lab.domain, d / "test-ca.pem", 30)
        print(via, "retained after restart", *read("Peer"), flush=True)
        check(lab.procs["A"].poll() is not None, "A still running")
        sightings = 0
        count = 0
        end = time.monotonic() + 15
        while time.monotonic() < end:
            sightings += int(visible("C", "Mac") or visible("Mac", "C"))
            read("Peer")
            count += 1
            time.sleep(.4)
        retired = read("Mac", False)
        print(via, "control reads", count, "retired visible", sightings, "result", *retired, flush=True)
        check(count >= 12 and not sightings and retired[1] == "unreachable", "review network withdrawal")
        print(via, "control after denial", *read("Peer"), flush=True)
        check(not lab.ask("D", "credential", "list")["credentials"], "relay gained authority")
        stop(lab.procs["go"])
        stop(lab.procs["control"])
    prior = records(d / "rust.jsonl")
    index = next(i for i, row in enumerate(prior) if row.get("grant", {}).get("expires_unix") == 0)
    check(not any(r.get("sampled_at") and r.get("source") == "Mac" for r in prior[index:]),
          "late read after withdrawal")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--warm", action="store_true", help="retain the original relay and member sessions")
    args = parser.parse_args()
    with ExitStack() as stack:
        run(Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory()))), args.warm)
