"""Opt-in native regional test with B as the first admission point and D as transport only.

An offline signer approves Mac and C. E is a separate outgoing disposable
publisher on the operator's Mac. D gets only an allow-listed network name,
never credentials of that network. No production service or system route is
modified. Runtime limit in Worker is 660s. Each path must recover in 75s.
"""

import argparse
import base64
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import tempfile
import time
from urllib import request

from easytier_lab import Lab, LOOP, check, wait_for, stop
from easytier_membership import Publication
from easytier_regions import Worker, address
from region_mac import source_address

HOP = "PublicServer_D"


def run(lab, aliases, release, verifier, use_a=False, pair=False, physical=None, handover=False,
        before_cold=None, sustain=False, task_exit=None, task_binary=None):
    check(not handover or (pair and physical), "device handover needs physical trial")
    check(not sustain or (pair and physical), "sustained observation requires a device pair")
    check((task_binary is None and task_exit is None) or
          (task_exit in ("relay", "source") and task_binary and handover and not sustain and not before_cold),
          "a separate disposable task trial is required")
    protected = physical and not task_exit
    primary = not pair or handover
    ips = {k: address(v) for k, v in aliases.items()}
    check(len(set(ips.values())) == 3, "use three separate approved hosts")
    if physical:
        from region_physical import options, member
        from device_links import Devices, profile
        check(pair and not use_a, "independent device pair only")
        lab.physical = physical
    origins = {k: source_address(v, options(physical, v) if physical else ())
               for k, v in aliases.items() if primary or k != "B"}
    if physical:
        check(len(set(origins.values())) == 1 and not set(origins.values()).intersection(ips.values()),
              "physical source must be independent")
    print("operator shares B egress", {k: v == ips["B"] for k, v in origins.items()}, flush=True)
    root = lab.directory
    local_read = lab.port() if protected else lab.forward
    lab.agent = secrets.token_hex(32)
    lab.dest = "C"
    lab.domain = "trial-c.invalid"
    lab.opener = request.build_opener(request.ProxyHandler({}))
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                    "-subj", "/CN=" + lab.domain, "-addext", "subjectAltName=DNS:" + lab.domain,
                    "-keyout", "trial.key", "-out", "trial.pem"], cwd=root, check=True, capture_output=True)
    service = secrets.token_hex(32)
    (root / "agent").write_text(lab.agent)
    (root / "observer").write_text(service)
    (root / "source.json").write_text(json.dumps(dict(
        source="Mac", listen=f"{LOOP}:{lab.local}", audit_file="mac.jsonl",
        agents=dict(observer=dict(token_file="agent", nodes=["C"])),
        nodes=dict(C=dict(endpoint=f"https://{lab.domain}:{local_read}",
                          private_ip=LOOP, ca_file="trial.pem", agent_token_files={"observer": "observer"})),
    )))
    if not pair:
        pub = Publication(lab, ("Mac", "C"))
        stop(lab.procs["Watch"])
        record, _ = pub.publish(1, ("Mac", "C"), ttl=540)
        public = pub.signer / "public.key"
        (pub.signer / "signer.pk8").unlink()
        state = root / "E"
        pub.call("init", state, lab.network, "E", public, record)

    def start_contact(role, base):
        mac = origins[role]
        cfg = dict(role=role, network=lab.network, ip=lab.ip[role], own=ips[role], remote=ips["C"],
                   core=base + "/easytier-core", cli=base + "/easytier-cli", native=True,
                   target=lab.target, rpc=lab.port(), listener=lab.port(), contacts={}, split=True,
                   extra_peers=[mac], second_origin=mac, expected=[lab.ip["Mac"], lab.ip["C"]])
        if role == "B" and not handover:
            binary = verifier.read_bytes()
            check(binary.startswith(b"\x7fELF") and len(binary) <= 4 * 1024 * 1024, "bad verifier")
            cfg.update(trial_primary=True, network_secret=lab.secret, local_key=lab.keys[role],
                       verifier=dict(binary=base64.b64encode(binary).decode(),
                                     checksum=hashlib.sha256(binary).hexdigest(),
                                     issuer=public.read_text(), signed=record.read_text()))
        else:
            cfg["forward_only"] = True
            if role == "B":
                cfg["trial_primary"] = True
            if use_a:
                from region_publisher import manager
                origin, _ = manager()
                check(origin not in ips.values(), "A not independent of relay hosts")
                cfg["extra_peers"].append(origin)
                cfg["second_origin"] = [mac, origin]
        worker = Worker(lab, role, aliases[role], cfg)
        lab.url[role] = f"tcp://{ips[role]}:{worker.local_port}"
        return worker

    if primary:
        b = start_contact("B", "/opt/clusterpilot/bin")
        if handover:
            check(b.call("members")["empty"], "unexpected membership on B")
            lab.url["B"] = member(lab, physical, ips["B"], b.local_port, "B")
    d = start_contact("D", "/opt/clusterpilot-relay")
    if physical:
        lab.url["D"] = member(lab, physical, ips["D"], d.local_port)
    check(d.call("members")["empty"], "unexpected membership on D")
    if primary:
        b.call("open")
    else:
        d.call("open")
    tail = [f"tcp://{ips['D']}:{d.port}"]
    target = dict(
        role="C", network=lab.network, own=ips["C"], remote=ips["B" if primary else "D"],
        extra_peers=[ips["D"]] if primary else [], handover=handover,
        ip=lab.ip["C"], rpc=lab.port(), listener=lab.port(), contacts={}, target=lab.target,
        core="/opt/clusterpilot-member/easytier-core", cli=release + "/easytier-cli",
        app=release + "/clusterpilot-node", split=True, deadline=True, caller="Mac",
        native=[f"tcp://{ips['B']}:{b.port}", *tail] if primary else tail,
        other="Mac", other_ip=lab.ip["Mac"], service=service,
        tls_key=(root / "trial.key").read_text(), pem=(root / "trial.pem").read_text())
    if pair:
        target["pair"] = dict(secret=lab.secret, key=lab.keys["C"])
    else:
        target["credential"] = pub.credentials["C"]
    if task_exit:
        from region_preview import Preview
        preview = Preview(lab, task_binary)
        target.update(task_exit=task_exit, job=dict(preview.configure("C"), review_source="Mac"))
    if protected:
        devices = Devices(lab, ("Mac",))
        target["device"] = dict(program=release + "/clusterpilot-device", public=devices.public.read_text(),
                                app_port=lab.port())
    c = Worker(lab, "C", aliases["C"], target)
    if protected:
        devices.keys["C"] = c.call("device-key")["public"]
        active = devices.issue(1, ["Mac", "C"], ["Mac"], ttl=600)
        revoked = devices.issue(2, ["C"], [], ttl=600)
        devices.no_signer()
        check(c.call("device-apply " + active.read_text())["version"] == 1, "C missing signed route")
        devices.apply("Mac", active)

    def client():
        if pair:
            lab.start("Mac", ["B", "D"] if handover and b.proc.poll() is None else ["D"], outbound_only=True)
        else:
            lab.start("Mac", ["B", "D"], credential=pub.credentials["Mac"])
        if protected:
            devices.serve("Mac", profile(True, local_read, lab.forward))
        lab.spawn("caller", [str(Path(os.environ["CP_CONTROLLER"]).resolve()), "controller", "source.json"])

        def check_local():
            with socket.create_connection((LOOP, lab.local), timeout=1):
                return True

        wait_for("local calling service", check_local, 8)

    def warm():
        r = d.call("links")
        return r["active"] >= 1 and r["local_active"] >= 2

    def path(via):
        other = c.call("observe")
        if not (other["cost"] == "relay(2)" and other["hop"] == via and other["local"]):
            return False
        return (any(p["ipv4"] == lab.ip["C"] and p["cost"] == "relay(2)" for p in lab.ask("Mac", "peer"))
                and any(p["hostname"] == "C" and p["next_hop_hostname"] == via
                        for p in lab.ask("Mac", "route")))

    pending = set()

    def sample(label, via, start=None, once=False):
        begin = start or time.monotonic()

        def call():
            if not path(via):
                return None
            value = lab.query()
            key = value["request_id"]
            if value.get("error") == "unreachable":
                check(not value.get("sampled_at") and "hostname" not in value, "cached failure")
                pending.add(key)
                print(label, "unreachable", key, flush=True)
                return None
            check("hostname" in value and key not in pending, "failed or reused read")
            return value

        sample = call() if once else wait_for(label, call, 75)
        check(sample is not None, "interruption during sustained observation")
        elapsed = time.monotonic() - begin
        check(elapsed <= 75 and path(via), "unstable route or exceeded 75s")
        rid = sample["request_id"]
        logs = list(map(json.loads, (root / "mac.jsonl").read_text().splitlines()))
        records = c.call("receipts")["rows"]
        for log in (logs, records):
            values = [v for v in log if v["request_id"] == rid]
            check(len(values) == 1 and values[0]["sampled_at"] == sample["sampled_at"]
                  and values[0]["agent"] == "observer" and values[0]["source"] == "Mac", "audit mismatch")
        row = next(v for v in records if v["request_id"] == rid)
        check(row["digest"] == hashlib.sha256(sample["hostname"].encode()).hexdigest(), "result mismatch")
        for r in records:
            if r["request_id"] in pending:
                print(label, "late", r["request_id"], r["result"], flush=True)
                check(r["result"] == "request_expired" and r["sampled_at"] is None
                      and r["digest"] == hashlib.sha256(b"").hexdigest(), "late request was sampled")
                pending.discard(r["request_id"])
        print(label, via, "ms", round(1000 * elapsed), rid, sample["sampled_at"], flush=True)
        return sample

    client()
    if task_exit:
        from region_task_exit import exercise
        check(set(lab.procs) == {"B","C","D","Mac","caller"}, "unexpected authority")
        sample("isolated job network", "PublicServer_B")
        return exercise(task_exit, lab, preview, b, c, d, path)
    if pair:
        allowed = {"C", "D", "Mac", "caller"}
        if physical:
            allowed.add("device-Mac")
        if handover:
            allowed.add("B")
        check(set(lab.procs) == allowed, "unexpected authority")
        if handover:
            sample("dual relay initial", "PublicServer_B")
            d.call("open")
            def both():
                counts = d.call("links")
                return counts["active"] >= 1 and counts["local_active"] >= 1
            wait_for("D ready for both endpoints", both, 45)
            check(b.call("members")["empty"] and d.call("members")["empty"], "unexpected authority")
            check(path("PublicServer_B"), "primary no longer selected before trial exit")
            print("warm D, both endpoints still selected B", flush=True)
            start = time.monotonic()
            b.close()
            lab.primary_stop.set()
            check(b.proc.poll() == 0, "temporary B not cleanly stopped")
            last = sample("new read after B stopped", HOP, start)
            d.call("close")
            wait_for("no route after both trial contacts disappear",
                     lambda: c.call("observe")["cost"] == "missing" and
                     not any(p["ipv4"] == lab.ip["C"] for p in lab.ask("Mac", "peer")), 55)
            unavailable = lab.query()
            failed_id = unavailable["request_id"]
            check(unavailable.get("error") == "unreachable" and not unavailable.get("sampled_at")
                  and unavailable.get("last_success_at") == last["sampled_at"] and "hostname" not in unavailable,
                  "failed read leaked a value")
            prior = [row for row in c.call("receipts")["rows"] if row["request_id"] == failed_id]
            check(not prior, "target executed while disconnected")
            pending.add(failed_id)
            print("both trial contacts lost, no stale sample", failed_id, flush=True)
            start = time.monotonic()
            d.call("open")
            sample("only D returned", HOP, start)
        else:
            sample("directly provisioned pair", HOP)
        if before_cold:
            # An external operator may wait for a separately approved outage.
            # Signatures and the first sample must already exist before that wait.
            before_cold()
            sample("retained pair", HOP)
        if physical:
            stop(lab.procs["device-Mac"])
        for role in ("caller", "Mac"):
            stop(lab.procs[role])
        start = time.monotonic()
        check(c.call("cold")["stage"] == "restarted", "pair target not ready")
        check(d.call("restart")["stage"] == "restarted", "pair relay not ready")
        client()
        first = sample("pair and relay cold restart", HOP, start)
        check(d.call("members")["empty"] and path(HOP), "pair authority at D")
        if sustain:
            # Stock credentials may lose their route well after the first read.
            # Do not retry a failed call or reset the observation interval.
            begin = time.monotonic()
            previous = begin
            longest = 0
            ids = {first["request_id"]}
            stamps = {first["sampled_at"]}
            while previous - begin < 120:
                time.sleep(3)
                value = sample("sustained pair", HOP, once=True)
                end = time.monotonic()
                longest = max(longest, end - previous)
                check(longest <= 25 and value["request_id"] not in ids and value["sampled_at"] not in stamps,
                      "interrupted observation or reused result")
                previous = end
                ids.add(value["request_id"])
                stamps.add(value["sampled_at"])
            check(len(ids) >= 7 and d.call("members")["empty"] and path(HOP), "incomplete sustained run")
            print("sustained verified samples", len(ids), "seconds", round(previous - begin, 2),
                  "longest interval", round(longest, 2), flush=True)
        if physical:
            from region_device import withdraw_device
            withdraw_device(lab, c, d, devices, active, revoked, local_read, lambda: path(HOP))
            return
        check(c.call("withdraw") == {"stage": "withdrawn", "version": 2}, "test withdrawal")
        attempted = set()

        def verify_denial():
            if not path(HOP):
                return False
            value = lab.query()
            key = value["request_id"]
            check(key not in attempted and "hostname" not in value and not value.get("sampled_at"),
                  "reused request or leaked result")
            attempted.add(key)
            source = [r for r in map(json.loads, (root / "mac.jsonl").read_text().splitlines())
                      if r["request_id"] == key]
            check(len(source) == 1 and source[0]["result"] == value.get("error")
                  and not source[0].get("sampled_at"), "bad source audit")
            records = [r for r in c.call("receipts")["rows"] if r["request_id"] in attempted]
            for r in records:
                check(r["result"] in ("request_expired", "forbidden") and not r["sampled_at"]
                      and r["digest"] == hashlib.sha256(b"").hexdigest()
                      and r["source"] == "Mac" and r["agent"] == "observer",
                      "request executed after withdrawal")
            check(len(records) == len({r["request_id"] for r in records}), "duplicate target audit")
            evidence = [r for r in records if r["request_id"] == key]
            print(stage, key, value.get("error"), len(evidence), flush=True)
            # A TLS probe and an existing HTTP client may have different transport
            # state during reconnection. Only a new, matched 403 proves withdrawal.
            if value.get("error") in ("unreachable", "request_expired"):
                return False
            check(value.get("error") == "forbidden" and len(evidence) == 1
                  and evidence[0]["result"] == "forbidden", "withdrawal did not reach target")
            return True

        for stage in ("after withdrawal", "after target reboot"):
            start = time.monotonic()
            if stage == "after target reboot":
                check(c.call("cold")["stage"] == "restarted", "pair target restart")
            lab.wait_for_forward("Mac", HOP, lab.domain, root / "trial.pem", 55)
            wait_for(stage, verify_denial, 75 - (time.monotonic() - start))
            check(path(HOP) and time.monotonic() - start <= 75 and d.call("members")["empty"],
                  "unstable withdrawal path or deadline exceeded")
        return
    sample("original", "B")
    d.call("open")
    pub.call("check", state)
    if use_a:
        from region_publisher import Outbound
        remote = Outbound(lab, ips["D"], d.local_port, public, record)
        pub.review({"B": "match"}, {"B": b.call("observation")})
    else:
        lab.start("E", ["D"], member_file=state / "members.json", outbound_only=True)
        pub.review({"B": "match", "E": "match"}, {"B": b.call("observation"), "E": pub.observe("E")})
    wait_for("warm D", warm, 55)
    sample("before B exits", "B")
    start = time.monotonic()
    b.close()
    check(b.proc.poll() is not None, "original contact still alive")
    sample("B stopped", HOP, start)
    check(warm() and d.call("members")["empty"], "expected forwarding only")
    for n in (("caller", "Mac") if use_a else ("caller", "Mac", "E")):
        stop(lab.procs[n])
    start = time.monotonic()
    check(c.call("cold")["stage"] == "restarted", "C reboot failed")
    pub.call("check", state)
    if use_a:
        remote.send("restart", "guarded")
    else:
        lab.start("E", ["D"], member_file=state / "members.json", outbound_only=True)
        pub.observe("E")
    client()
    last = sample("cold after B exits", HOP, start)
    check(d.call("members")["empty"] and warm() and b.proc.poll() is not None, "new authority at relay")
    d.call("close")
    wait_for("route gone", lambda: c.call("observe")["cost"] == "missing" and
             not any(p["ipv4"] == lab.ip["C"] for p in lab.ask("Mac", "peer")), 55)
    failed = lab.query()
    check(failed.get("error") == "unreachable" and failed.get("last_success_at") == last["sampled_at"]
          and "hostname" not in failed and not failed.get("sampled_at"), "reported stale success")
    pending.add(failed["request_id"])
    print("both absent", failed["request_id"], "last", failed["last_success_at"], flush=True)
    start = time.monotonic()
    d.call("open")
    sample("restored D", HOP, start)
    print("source-only records", sorted(pending), flush=True)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--primary", required=True)
    p.add_argument("--target", required=True)
    p.add_argument("--standby", required=True)
    p.add_argument("--release", required=True)
    p.add_argument("--verifier", type=Path)
    p.add_argument("--device-interface", help="Mac physical interface for disposable --pair with device TLS")
    p.add_argument("--handover", action="store_true", help="use two isolated foreign relays, then stop trial B")
    p.add_argument("--sustain", action="store_true", help="require two minutes of new reads after cold restart")
    p.add_argument("--task-exit", choices=("relay", "source"), help="dedicated disposable task network")
    p.add_argument("--task-binary", type=Path, help="isolated Linux preview test binary")
    p.add_argument("--publisher-on-a", action="store_true")
    p.add_argument("--pair", action="store_true", help="independent disposable two-member overlay")
    args = p.parse_args()
    check(not (args.pair and args.publisher_on_a), "pair has no publisher")
    check(args.pair or args.verifier, "contact verifier required")
    check(re.fullmatch(r"/opt/clusterpilot-releases/trial-[a-z0-9-]+", args.release), "trial directory")
    with ExitStack() as stack:
        run(Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory()))),
            dict(B=args.primary, C=args.target, D=args.standby), args.release, args.verifier, args.publisher_on_a,
            args.pair, args.device_interface, args.handover, sustain=args.sustain, task_exit=args.task_exit,
            task_binary=args.task_binary)
