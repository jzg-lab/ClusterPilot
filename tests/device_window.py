"""Loopback/no-TUN: same B/observer -> C read scopes as the deployed pilot.

A signs two separate decisions. The disposable device bridge, application TLS
and real Go/Rust deadline and read-window checks are all on this path.
"""
import argparse
import hashlib
from contextlib import ExitStack
import json
import os
from pathlib import Path
import secrets
import socket
import ssl
import subprocess
import tempfile
import time
from urllib import request, error

from device_links import Devices, profile
from easytier_lab import Lab, LOOP, LocalTLS, check, wait_for, stop
from easytier_retirement import records
from easytier_shared import shared


def run(lab, *, integrated=True, previous_node=None, same_port=False, direct=False):
    d = lab.directory
    binary = str(Path(os.environ["CP_CONTROLLER"]).resolve())
    devices = Devices(lab, ("B", "C"))
    v1 = devices.issue(1, ["B", "C"], ["B"], ttl=604800)
    v2 = devices.issue(2, ["B", "C"], [])
    v3 = devices.issue(3, ["B", "C"], ["B"], ttl=604800)
    devices.no_signer()
    if not same_port:
        for name in ("B", "C"):
            devices.apply(name, v1)
    lab.launch_apps(origin="B")
    stop(lab.procs["rust"])
    stop(lab.procs["go"])
    target, inner, outer = lab.port(), lab.port(), lab.port()
    b_management = lab.port()
    if same_port:
        inner = target
    lab.forwards = {"B": (lab.forward, "C", inner)}
    lab.listening["C"] = inner
    for name in ("admin-token", "admin-registration", "owner"):
        (d / name).write_text(secrets.token_hex(32))
    key = subprocess.run([binary, "read-keygen", "seed"], cwd=d, capture_output=True,
                         check=True, timeout=5).stdout.decode().strip()
    path = Path(lab.node_config)
    node = json.loads(path.read_bytes())
    node.update(version=2, listen=f"{LOOP}:{target}")
    node["callers"][0].update(read_window_key=key, agent="observer", read_resources=True, require_deadline=True)
    node["callers"].append(dict(source="A", agent="controller", token_file="admin-token", read_hostname=True))
    if integrated:
        node["device_reads"] = dict(source="B", listen=inner, directory=str(d / "C"),
                                    network=lab.network, authority=devices.public.read_text())
    if same_port:
        node["device_reads"]["shared"] = True
        b_node = dict(listen=f"{LOOP}:{b_management}", node="B", version=2, audit_file="b-node.jsonl",
                      key_file="test.key", cert_file="test.pem", callers=[
                          dict(source="A",agent="controller",token_file="admin-registration",read_hostname=True)],
                      device_client=dict(target="C", listen=outer, remote=f"{LOOP}:{lab.forward}",
                                         directory=str(d/"B"), network=lab.network, authority=devices.public.read_text()))
        (d / "b-node.json").write_text(json.dumps(b_node))
    path.write_text(json.dumps(node))
    src = json.loads((d / "source.json").read_bytes())
    src["agents"] = {"observer": dict(token_file=lab.token_file, nodes=["C"], resource_nodes=["C"])}
    src["nodes"]["C"].update(endpoint=f"https://{lab.domain}:{outer}",
                             agent_token_files={"observer": "target-identity"})
    (d / "source.json").write_text(json.dumps(src))

    def ready(port):
        with socket.create_connection((LOOP, port), timeout=1):
            return True

    def start():
        if direct:
            lab.start("C")
            lab.start("B", ["C"], outbound_only=True)
        else:
            shared(lab)
            lab.start("B", ["D"], outbound_only=True)
            lab.start("C", ["D"], outbound_only=True)
        if not integrated:
            devices.serve("C", profile(False, inner, target, "B"))
        if same_port:
            lab.spawn("rust-B", [lab.rust_bin, "b-node.json"])
            wait_for("B device manager", lambda: ready(b_management), 8)
        else:
            devices.serve("B", profile(True, outer, lab.forward, "B"))
        lab.spawn("rust", [lab.rust_bin, lab.node_config])
        lab.spawn("go", [binary, "controller", "source.json"])
        wait_for("receiver", lambda: ready(target), 8)
        wait_for("caller", lambda: ready(lab.local), 8)
        wait_for("direct" if direct else "relay", route_up, 25)

    def route_up():
        if direct:
            return lab.path_ready("DIRECT")
        return (all(any(h["hostname"] == other and h["next_hop_hostname"] == "PublicServer_D"
                        for h in lab.ask(name, "route")) for name, other in [("B", "C"), ("C", "B")])
                and not lab.ask("D", "credential", "list")["credentials"])

    def warm(keep=False):
        ctx = ssl.create_default_context(cafile=str(d / "test-ca.pem"))

        def attempt():
            channel = LocalTLS(lab.domain, outer, context=ctx, timeout=3)
            try:
                channel.connect()
                if keep:
                    return channel
                channel.close()
                return True
            except (ssl.SSLEOFError, ConnectionError, socket.timeout):
                channel.close()
                return False
        return wait_for("nested TLS", attempt, 12)

    def entry_check(actor, via_device, expected, action="hostname"):
        # A and B have legitimate, different local application identities.
        # Only the registered listener may serve the corresponding identity.
        headers = {"X-Request-ID": secrets.token_hex(16),
                   "Authorization": "Bearer " + ((d / "admin-token").read_text() if actor == "A" else lab.mac_service),
                   "X-ClusterPilot-Deadline-Ms": str(int(time.time() * 1000) + 6000)}
        channel = warm(keep=True) if via_device else LocalTLS(
            lab.domain, target, context=ssl.create_default_context(cafile=str(d / "test-ca.pem")), timeout=3)
        try:
            channel.request("GET", "/v1/" + action, headers=headers)
            response = channel.getresponse()
            body = json.loads(response.read())
            rid = headers["X-Request-ID"]
            rows = [r for r in records(d / "rust.jsonl") if r["request_id"] == rid]
            check(len(rows) == 1 and rows[0]["source"] == actor and body["request_id"] == rid,
                  "missing entry evidence")
            check(response.status == expected and rows[0]["result"] == ("ok" if expected == 200 else "forbidden"),
                  "wrong listener decision")
            check((expected == 200) == bool(body.get(action)) == bool(body.get("sampled_at"))
                  == bool(rows[0].get("sampled_at")), "wrong entry sample")
            check((expected == 403) == bool(rows[0].get("device_entry_denied")), "missing entry decision")
            print(actor, "protected" if via_device else "management", expected, rid, flush=True)
        finally:
            channel.close()

    def dispatch(artifact, recipients, refused=False):
        cfg = dict(listen=f"{LOOP}:{lab.port()}",audit_file="admin.jsonl",inventory_token_file="owner",
                   nodes={r:dict(endpoint=f"https://{lab.domain}:{port}", private_ip=LOOP, ca_file="test-ca.pem",
                                 token_file=tok) for r,port,tok in [
                                     ("C",target,"admin-token"), ("B",b_management,"admin-registration")]},
                   device_roster=dict(file=str(artifact),recipients=recipients))
        (d / "admin.json").write_text(json.dumps(cfg))
        before = len(records(d / "admin.jsonl"))
        lab.spawn("A", [binary,"controller","admin.json"])
        wait_for("roster delivery",lambda: len(records(d / "admin.jsonl"))==before+len(recipients),12)
        stop(lab.procs["A"])
        rows=records(d/"admin.jsonl")[before:]
        check({row["node"] for row in rows}==set(recipients),"wrong destinations")
        for row in rows:
            check(row["action"]=="device_roster","expected device evidence")
            rid=row["request_id"]
            path=d/("rust.jsonl" if row["node"]=="C" else "b-node.jsonl")
            matching=[r for r in records(path) if r["request_id"]==rid]
            check(len(matching)==1,
                  f"missing application receipt node={row['node']} id={rid} "
                  f"controller={row.get('result')} phase={row.get('failure_phase')} "
                  f"detail={row.get('detail')} target_rows={len(matching)}")
            if refused:
                check(row["result"]=="unconfirmed" and matching[0]["result"]=="roster_unconfirmed","old roster accepted")
            else:
                check(row["result"]=="ok" and row["device_roster"]==matching[0]["roster"]
                      and row["device_roster"]["sha256"]==hashlib.sha256(artifact.read_bytes()).hexdigest(),
                      "wrong roster receipt")
            print("roster",row["node"],row["device_roster"]["version"],row["result"],rid,flush=True)

    def decide(withdraw):
        endpoint = dict(endpoint=f"https://{lab.domain}:{target}", private_ip=LOOP, ca_file="test-ca.pem")
        plan = dict(source="B", node="C", agent="observer", version=node["version"], read_hostname=True,
                    read_resources=True, withdraw=withdraw)
        cfg = dict(listen=f"{LOOP}:{lab.port()}", audit_file="admin.jsonl", inventory_token_file="owner",
                   read_window_seed_file="seed", read_windows=[plan], nodes={
                       "C": dict(endpoint, token_file="admin-token"),
                       "B": dict(endpoint, token_file="admin-registration")})
        (d / "admin.json").write_text(json.dumps(cfg))
        before = len(records(d / "admin.jsonl"))
        lab.spawn("A", [binary, "controller", "admin.json"])
        wait_for("signed window", lambda: len(records(d / "admin.jsonl")) > before, 10)
        stop(lab.procs["A"])
        event = records(d / "admin.jsonl")[-1]
        rows = [r for r in records(d / "rust.jsonl") if r["request_id"] == event["request_id"]]
        check(event["result"] == "ok" and len(rows) == 1 and rows[0]["result"] == "ok", "window mismatch")
        grant = rows[0]["grant"]
        check(grant["agent"] == "observer" and grant["source"] == "B" and grant["node"] == "C"
              and grant["version"] == node["version"]
              and grant["read_hostname"] and grant["read_resources"] and
              grant["expires_unix"] == (0 if withdraw else grant["issued_unix"] + 604800), "wrong read scope")
        print("withdrawn" if withdraw else "confirmed 604800s", event["request_id"], flush=True)

    seen = set()
    def attempt(operation, expected):
        check("A" not in lab.procs or lab.procs["A"].poll() is not None, "A still running")
        check(route_up(), "missing underlying transport")
        req = request.Request(f"http://{LOOP}:{lab.local}/v1/nodes/C/{operation}",
                              headers={"Authorization": "Bearer " + lab.agent})
        try:
            response = lab.opener.open(req, timeout=12)
        except error.HTTPError as ex:
            response = ex
        with response:
            result = json.load(response)
        rid = result["request_id"]
        check(rid not in seen, "request was reused")
        seen.add(rid)

        def matched(name):
            return [r for r in records(d / name) if r["request_id"] == rid]
        left, right = matched("go.jsonl"), matched("rust.jsonl")
        if expected != "unreachable" and result.get("error") == "unreachable":
            # Distinguish a failed connection from a response lost after the
            # target made its decision. Never log headers, tokens or samples.
            def evidence(rows):
                return [(row.get("result"), row.get("failure_phase"), row.get("at"),
                         row.get("deadline_ms"), row.get("device_version"), bool(row.get("sampled_at")))
                        for row in rows]

            check(len(left) == 1 and left[0]["result"] == "unreachable" and not right
                  and not left[0].get("sampled_at") and not result.get("sampled_at")
                  and "hostname" not in result and "resources" not in result,
                  f"unexpected failed sample {rid} {operation} expected={expected} "
                  f"integrated={integrated} shared={same_port} source={evidence(left)} target={evidence(right)}")
            print(operation, "transient transport, no target record", rid, flush=True)
            return False
        check(len(left) == 1 and left[0]["result"] == expected and result.get("error", "ok") == expected,
              "bad result for " + operation + ", expected " + expected + ", got " + str(result.get("error")))
        check(len(right) == int(expected != "unreachable"), "unexpected target sample")
        if integrated and right:
            check(right[0]["device_version"] == active_version, "unverified or stale device entry")
        for r in left + right:
            check(r["source"] == "B" and r["agent"] == "observer" and r["result"] == expected
                  and r.get("sampled_at") == result.get("sampled_at"), "audit mismatch")
        check((expected == "ok") == bool(result.get("sampled_at"))
              and (expected == "ok") == bool(result.get(operation)), "missing result or leaked data")
        check(route_up(), "path changed while reading")
        if right:
            check(left[0].get("deadline_ms") == right[0].get("deadline_ms") and left[0].get("deadline_ms"),
                  "deadline changed or missing")
        print("direct" if direct else "relay", operation, expected, rid, flush=True)
        return True

    def read(operation, expected):
        # Observe bounded convergence, never resend a write or reuse a request ID.
        for _ in range(3):
            if attempt(operation, expected):
                return
            warm()
        raise RuntimeError("no matched application response within three observations")

    def cold():
        for name in ("go", "rust", "device-B", "device-C", "rust-B", "B", "C", "D"):
            if name in lab.procs:
                stop(lab.procs[name])
        start()

    if integrated and previous_node:
        # Start at the old service version with a real, still-valid read window.
        # First update just the binary. Enabling the extra listener is a separate
        # policy change and must not carry the old window into the new version.
        legacy = {k: v for k, v in node.items() if k != "device_reads"}
        path.write_text(json.dumps(legacy))
        lab.spawn("rust", [previous_node, path])
        wait_for("legacy target", lambda: ready(target), 8)
        decide(False)
        entry_check("B", False, 200)
        lab.spawn("rust", [lab.rust_bin, path])
        wait_for("compatible target", lambda: ready(target), 8)
        entry_check("A", False, 200)
        entry_check("B", False, 200, "resources")
        stop(lab.procs["rust"])
        path.write_text(json.dumps(node))
        floor = d / "rust.jsonl.policy"
        before = floor.read_bytes()
        same = subprocess.run([lab.rust_bin, path], cwd=d, capture_output=True, timeout=5)
        check(same.returncode == 1 and floor.read_bytes() == before, "unversioned entry change")
        node["version"] += 1
        path.write_text(json.dumps(node))
        print("old read window preserved on binary upgrade, higher policy required for device reads",
              flush=True)
    active_version = 1
    start()
    if same_port:
        entry_check("A", False, 200)
        entry_check("B", False, 403)
        read("resources","unreachable")
        dispatch(v1,["C","B"])
    warm()
    read("hostname", "read_window_missing")
    decide(False)
    read("resources", "ok")
    if integrated:
        entry_check("A", False, 200)
        entry_check("B", False, 403)
        entry_check("B", False, 403, "resources")
        entry_check("A", True, 403)
    cold()
    warm()
    read("hostname", "ok")
    if integrated:
        # After a restart without access to the pinned device directory, A
        # can still manage the target. Restoring the same store needs no grant.
        stop(lab.procs["rust"])
        (d / "C").rename(d / "offline")
        try:
            lab.spawn("rust", [lab.rust_bin, lab.node_config])
            wait_for("management without device files", lambda: ready(target), 8)
            wait_for("device listener without device files", lambda: ready(inner), 8)
            read("resources", "unreachable")
            entry_check("A", False, 200)
            entry_check("B", False, 403)
        finally:
            (d / "offline").rename(d / "C")
        warm()
        read("resources", "ok")
    held = warm(keep=True)
    before = time.monotonic()
    if same_port:
        dispatch(v2,["C"])
    else:
        devices.apply("C", v2)
    try:
        try:
            check(held.sock.recv(1) == b"", "unexpected traffic on revoked stream")
        except (ConnectionResetError, ssl.SSLEOFError):
            pass
    finally:
        held.close()
    print("closed pre-existing device flow ms", round(1000 * (time.monotonic() - before)), flush=True)
    time.sleep(.8)
    read("resources", "unreachable")
    if integrated:
        entry_check("B", False, 403)
        entry_check("A", False, 200)
    if same_port:
        dispatch(v1, ["C"], refused=True)
        dispatch(v3, ["C"])
    else:
        devices.apply("C", v3)
    active_version = 3
    time.sleep(.8)
    # B missed the removal and still has the same key. The new route
    # generation must fail the old ALPN on an otherwise working connection.
    read("hostname", "unreachable")
    if same_port:
        dispatch(v3, ["B","C"])
    else:
        devices.apply("B", v3)
    warm()
    read("resources", "ok")
    decide(True)
    read("hostname", "read_window_withdrawn")
    cold()
    warm()
    read("resources", "read_window_withdrawn")
    if integrated:
        entry_check("B", False, 403)
        entry_check("A", False, 200)
        rollback_checks(lab, node, path, target, ready, entry_check, previous_node)


def rollback_checks(lab, node, path, target, ready, entry_check, previous_node):
    stop(lab.procs["rust"])
    d = lab.directory
    floor = d / "rust.jsonl.policy"

    def rejected(candidate, binary=None):
        before = floor.read_bytes()
        path.write_text(json.dumps(candidate))
        p = subprocess.run([binary or lab.rust_bin, path], cwd=d, capture_output=True, timeout=5)
        check(p.returncode == 1 and floor.read_bytes() == before, "accepted unsafe configuration")
        if binary:
            check(b"device_required" in p.stderr, "old binary failed for unrelated reason")
            print("earlier binary rejected the protected policy", flush=True)

    legacy = {k: v for k, v in node.items() if k != "device_reads"}
    recovery_version = node["version"] + 1
    rejected(legacy)
    rejected(dict(legacy, version=recovery_version))
    if previous_node:
        rejected(dict(legacy, version=recovery_version), previous_node)
    rejected(dict(node, device_reads=dict(node["device_reads"], network="different")))
    rejected(dict(node, version=recovery_version, device_reads=dict(node["device_reads"], source="Other")))
    # A-only recovery must remain possible. Its higher policy cannot forget
    # the protected listener requirement when peers return later.
    recovery = dict(legacy, version=recovery_version, callers=[node["callers"][1]])
    path.write_text(json.dumps(recovery))
    lab.spawn("rust", [lab.rust_bin, path])
    wait_for("management recovery", lambda: ready(target), 8)
    entry_check("A", False, 200)
    stop(lab.procs["rust"])
    rejected(dict(legacy, version=recovery_version + 1))
    if previous_node:
        rejected(dict(legacy, version=recovery_version + 1), previous_node)
    rejected(node)
    check(json.loads(floor.read_bytes())["device_required"] is True, "lost protected entry floor")
    print("A-only recovery, older or unguarded policies refused", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--previous-node", type=Path, help="locally rebuilt node from before device_reads")
    parser.add_argument("--direct", action="store_true", help="two real no-TUN peers, no relay process")
    args = parser.parse_args()
    for mode, same_port in ([(True, True)] if args.direct else [(True, True), (True, False), (False, False)]):
        with ExitStack() as stack:
            print("shared listener" if same_port else "integrated target" if mode else "standalone bridge", flush=True)
            run(Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory()))), integrated=mode, same_port=same_port, direct=args.direct,
                previous_node=args.previous_node.resolve() if args.previous_node else None)
