"""Opt-in trial for two authorized Linux hosts with existing SSH and ClusterPilot.

Temporary members B and C are separate from production. Only the disposable
contacts D and E use SSH reverse forwards. A direct path is IPv4 TCP from B to a
source-restricted gate on C itself, with no third machine in the data path.
"""

import argparse
import base64
import hashlib
import ipaddress
import json
from pathlib import Path
import re
import secrets
import select
import shlex
import subprocess
import tempfile
import time
from contextlib import ExitStack

from easytier_lab import Lab, check, wait_for, stop, LOOP
from easytier_membership import Publication
from region_preview import Preview


def address(alias):
    check(re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]+", alias), "use configured SSH aliases")
    config = subprocess.check_output(["ssh", "-G", alias], text=True, stderr=subprocess.DEVNULL)
    addr = next(line.split()[1] for line in config.splitlines() if line.startswith("hostname "))
    check(ipaddress.IPv4Address(addr).is_global, "requires a known IPv4 address")
    return addr


class Worker:
    def __init__(self, lab, name, alias, cfg):
        self.name = name
        opts = [
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "ConnectTimeout=25",
            "-o",
            "ServerAliveInterval=10",
            "-o",
            "ServerAliveCountMax=2",
            "-o",
            "ControlMaster=no",
            "-o",
            "ControlPath=none",
            "-o",
            "LogLevel=QUIET",
        ]
        if cfg.get("native"):
            check(not cfg["contacts"], "unexpected SSH redirection")
            opts.extend(["-o", "ClearAllForwardings=yes", "-o", "ForwardAgent=no"])
        if getattr(lab, "physical", None):
            from region_physical import options
            check(cfg.get("native") and (name in ("C", "D") or (name == "B" and cfg.get("forward_only"))),
                  "only authorized native pair and disposable relays")
            opts.extend(options(lab.physical, alias))
        for peer, port in cfg["contacts"].items():
            local = lab.url[peer].rsplit(":", 1)[1]
            opts.extend(["-R", f"{LOOP}:{port}:{LOOP}:{local}"])
        script = Path(__file__).with_name(
            "region_guarded_member.py" if cfg.get("guarded") else "region_member.py"
        ).read_text()
        command = [
            "systemd-run",
            "--quiet",
            "--collect",
            "--wait",
            "--pipe",
            "--unit=" + lab.network + "-" + name,
            "-p",
            "RuntimeMaxSec=660s",
            "-p",
            "DynamicUser=yes",
            "-p",
            "PrivateTmp=yes",
            "-p",
            "PrivateDevices=yes",
            "-p",
            "ProtectSystem=strict",
            "-p",
            "ProtectHome=yes",
            "-p",
            "NoNewPrivileges=yes",
            "-p",
            "MemoryMax=144M" if cfg.get("native") and (cfg.get("verifier") or cfg.get("device") or cfg.get("guarded")) else ("MemoryMax=104M" if cfg.get("job") and name=="C" else "MemoryMax=80M"),
            "-p",
            "MemorySwapMax=0",
            "-p",
            "CPUQuota=40%",
            "-p",
            "IPAddressDeny=any",
            "-p",
            "IPAddressAllow=localhost",
            "-p",
            "IPAddressAllow=" + " ".join([cfg["remote"], *cfg.get("extra_peers", [])]),
            "/usr/bin/python3",
            "-Iu",
            "-c",
            script,
        ]
        p = subprocess.Popen(
            ["ssh", "-T", *opts, alias, shlex.join(command)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        self.proc = p
        lab.stack.callback(self.close)
        lab.procs[name] = p
        ready = self.call(json.dumps(cfg), 65)
        self.port = ready.pop("port", None)
        self.local_port = ready.pop("local_port", None)
        print(name, ready, flush=True)
        check(
            ready.get("stage") == "ready" and all(ready[k] for k in ("contact", "rpc", "app")),
            "worker unavailable",
        )

    def call(self, msg, timeout=18):
        self.proc.stdin.write(msg + "\n")
        self.proc.stdin.flush()
        check(select.select([self.proc.stdout], [], [], timeout)[0], self.name + " timed out")
        line = self.proc.stdout.readline()
        check(line, self.name + " closed")
        result = json.loads(line)
        check(result.get("stage") != "error", self.name + " worker: " + str(result.get("category")))
        return result

    def close(self):
        if self.proc.poll() is None:
            try:
                result = self.call("exit", 10)
                if result.get("stage") == "clean":
                    print(self.name, "temporary processes stopped", result.get("memory"), flush=True)
                self.proc.wait(timeout=6)
            except Exception:
                stop(self.proc)


def trial(lab, aliases, release, long_recovery, split, binary, verifier, native=None, standby_dir=None, deadline=False, mac_preview=None, mac_direct=False):
    ips = {n: address(v) for n, v in aliases.items()}
    check(len(ips) == len(set(ips.values())), "use separate authorized machines")
    subprocess.run(
        [
            "openssl",
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "1",
            "-subj",
            "/CN=trial-c.invalid",
            "-addext",
            "subjectAltName=DNS:trial-c.invalid",
            "-keyout",
            "trial.key",
            "-out",
            "trial.pem",
        ],
        cwd=lab.directory,
        capture_output=True,
        check=True,
    )
    pem = (lab.directory / "trial.pem").read_text()
    # The original issuer is already gone when the replacement starts.
    preview = Preview(lab, binary or mac_preview) if binary or mac_preview else None
    members = ("Mac", "C") if mac_preview else (("B", "C", "Mac") if preview or verifier else ("B", "C"))
    issuer = Publication(lab, members)
    stop(lab.procs["Watch"])
    signed, digest = issuer.publish(1, members, ttl=580)
    if mac_preview:
        from region_mac import run_mac
        return run_mac(lab, Worker, issuer, signed, aliases, ips, release, native, pem, standby_dir, preview, mac_direct)
    if native:
        from region_native import run_native
        return run_native(lab, Worker, issuer, signed, aliases, ips, release, native, pem, standby_dir, deadline)
    for name in ("D",) if verifier else ("D", "E"):
        issuer.call("init", lab.directory / name, lab.network, name, issuer.signer / "public.key", signed)

    def start_contact(name):
        contact = lab.directory / name
        issuer.call("render", contact)
        issuer.call("check", contact)
        lab.start(name, member_file=contact / "members.json")
        check(issuer.observe(name)["digest"] == digest, "contact metadata mismatch")

    start_contact("D")
    if split:
        contact = lab.directory / "E"
        config = dict(
            role="E",
            network=lab.network,
            ip=lab.ip["E"],
            contacts={},
            target=lab.target,
            own=ips["C"],
            remote=ips["B"],
            listener=lab.port(),
            rpc=lab.port(),
            split=True,
            core="/opt/clusterpilot-member/easytier-core",
            cli=release + "/easytier-cli",
            network_secret=lab.secret,
            local_key=lab.keys["E"],
            expected=[lab.ip["B"], lab.ip["C"]],
        )
        if verifier:
            program = verifier.read_bytes()
            check(0 < len(program) <= 4 * 1024 * 1024 and program.startswith(b"\x7fELF"), "invalid verifier")
            config["verifier"] = dict(
                binary=base64.b64encode(program).decode(),
                checksum=hashlib.sha256(program).hexdigest(),
                issuer=(issuer.signer / "public.key").read_text(),
                signed=signed.read_text(),
            )
        else:
            issuer.call("render", contact)
            issuer.call("check", contact)
            config["projection"] = (contact / "members.json").read_text()
        standby = Worker(lab, "E", aliases["C"], config)

        def confirm_backup():
            if verifier:
                status = standby.call("observation")
            else:
                status = issuer.call("observe", contact, stdin=json.dumps(standby.call("members")).encode())
            check(status["digest"] == digest, "backup member metadata mismatch")

        confirm_backup()

        def mac_present():
            return any(p["ipv4"] == lab.ip["Mac"] and p["cost"] == "p2p" for p in lab.ask("D", "peer"))

        def check_publications(remote):
            issuer.review(
                {"D": "match", "E": remote}, {"D": issuer.observe("D"), "E": standby.call("observation")}
            )

        if verifier:
            check_publications("match")
            lab.start("Mac", ["D"], credential=issuer.credentials["Mac"])
            wait_for("Mac was a member before the change", mac_present, 20)
            stop(lab.procs["Mac"])
            print("Mac admitted in v1, now stopped", flush=True)
    service = secrets.token_hex(32)
    workers = {}
    for n in ("C", "B"):
        args = dict(
            role=n,
            network=lab.network,
            core="/opt/clusterpilot/bin/easytier-core"
            if n == "B"
            else "/opt/clusterpilot-member/easytier-core",
            app=release + ("/clusterpilot" if n == "B" else "/clusterpilot-node"),
            credential=issuer.credentials[n],
            ip=lab.ip[n],
            own=ips[n],
            remote=ips["C" if n == "B" else "B"],
            contacts={k: lab.port() for k in ("D", "E")},
            listener=lab.port(),
            rpc=lab.port(),
            pem=pem,
            service=service,
            target=lab.target,
        )
        if split:
            args.pop("contacts")
            endpoint = f"{ips['C']}:{standby.port}" if n == "B" else f"{LOOP}:{standby.local_port}"
            args.update(contacts={"D": lab.port()}, standby="tcp://" + endpoint, split=True)
        args["cli"] = "/opt/clusterpilot/bin/easytier-cli" if n == "B" else release + "/easytier-cli"
        args["other"] = "C" if n == "B" else "B"
        args["other_ip"] = lab.ip[args["other"]]
        if n == "B":
            args.update(
                controller=lab.port(), target_ip=lab.ip["C"], forward=lab.port(), agent=secrets.token_hex(32)
            )
        else:
            args.update(tls_key=(lab.directory / "trial.key").read_text())
        if preview:
            args["job"] = preview.configure(n)
        workers[n] = Worker(lab, n, aliases[n], args)

    b, c = workers["B"], workers["C"]
    started = time.monotonic()
    requests = set()
    previous = []
    print("rendezvous", [(q.get("hostname"), q.get("cost")) for q in lab.ask("D", "peer")], flush=True)

    def observe():
        nonlocal previous
        states = []
        for w in (b, c):
            row = w.call("observe")
            states.append((row["cost"], row["hop"], row["size"], row["local"]))
        if states != previous:
            print("paths", round(time.monotonic() - started, 2), states, flush=True)
            previous = states
        return states

    def match(state, rows):
        return all(
            local
            and (
                (x == "p2p" and hop == "DIRECT") if state == "direct" else (x == "relay(2)" and hop == relay)
            )
            for x, hop, _, local in rows
        )

    def verify_query():
        row = b.call("query")
        check(row["request_id"] not in requests, "repeated request id")
        requests.add(row["request_id"])
        if row["result"] == "unreachable":
            print("service unavailable", row["request_id"], flush=True)
            return
        check(row["fresh"] and row["result"] == "ok", "no fresh service sample")
        other = c.call("receipt")
        check(
            all(row[k] == v for k, v in other.items())
            and other["source"] == "B"
            and other["agent"] == "observer"
            and other["node"] == "C"
            and other["action"] == "hostname",
            "two-end audit mismatch",
        )
        return row

    def prove(label, state, seconds, during_recovery=False):
        begin = time.monotonic()
        interim = begin + 55

        def invoke():
            nonlocal interim
            before = observe()
            checking_relay = during_recovery and time.monotonic() >= interim and match("relay", before)
            if not (checking_relay or match(state, before)):
                if during_recovery:
                    time.sleep(2)
                return
            row = verify_query()
            if not row:
                return
            after = observe()
            gate = c.call("state")
            expected = "relay" if checking_relay else state
            confirmed = match(expected, after) and ((gate["active"] > 0) == (expected == "direct"))
            elapsed = round(time.monotonic() - begin, 2)
            print(
                label,
                expected if confirmed else "uncertain",
                elapsed,
                "s",
                row["request_id"],
                row["sampled_at"],
                row["elapsed_ms"],
                "ms",
                after,
                gate,
                flush=True,
            )
            if checking_relay:
                interim = time.monotonic() + 55
            elif confirmed and elapsed <= seconds:
                return row

        try:
            return wait_for(label, invoke, seconds)
        except TimeoutError:
            print(label, "timeout", observe(), c.call("state"), flush=True)
            if lab.procs["D"].poll() is None:
                rows = lab.ask("D", "peer")
                print(
                    "D knows members",
                    {name: any(p["ipv4"] == lab.ip[name] for p in rows) for name in ("B", "C")},
                    flush=True,
                )
            if split:
                print("E sees members", standby.call("links"), flush=True)
            raise

    def known_by(name):
        joined = {p["ipv4"] for p in lab.ask(name, "peer") if p["cost"] == "p2p"}
        return {lab.ip["B"], lab.ip["C"]}.issubset(joined)

    relay = "D"
    if split:
        # Keep the contact role on C separate from the C service, its user, and its credential.
        # Neither ordinary member can establish a direct connection during this test.
        prove("D is the only active relay", "relay", 60)
        status = standby.call("links")
        check(
            not status["ready"] and status["active"] == status["local_active"] == 0,
            "backup connected too early",
        )
        if preview:
            preview.start(issuer)
        start = time.monotonic()
        stop(lab.procs["D"])
        relay = "E"
        standby.call("open")

        def both_joined():
            result = standby.call("links")
            return result["ready"] and result["active"] > 0 and result["local_active"] > 0

        wait_for("remote E sees ordinary members", both_joined, 60)
        prove("D gone, native E relay", "relay", 90)
        print("first recovery confirmed", round(time.monotonic() - start, 2), "s", flush=True)
        if preview:
            preview.finish(b, c, lambda: both_joined() and match("relay", observe()))
        for worker in (b, c):
            check(worker.call("restart", 24).get("stage") == "restarted", "member did not restart")
        wait_for("both ordinary devices rejoined E", both_joined, 40)
        prove("restart using E without D", "relay", 90)
        check(standby.call("restart", 24).get("stage") == "restarted", "backup did not restart")
        confirm_backup()
        wait_for("E accepted both after its own restart", both_joined, 45)
        prove("E restarted separately", "relay", 90)
        if verifier:
            # E still has v1. D is independent of both endpoints but reachable only via the lab SSH forwards.
            next_signed, digest = issuer.publish(2, ["B", "C"], ttl=300)
            issuer.call("apply", lab.directory / "D", next_signed)
            start_contact("D")
            check_publications("behind")
            start = time.monotonic()
            standby.call("close")
            relay = "D"
            wait_for("both B and C at D", lambda: known_by("D"), 65)
            prove("independent D carries traffic while E is gated", "relay", 90)
            print("D recovery confirmed", round(time.monotonic() - start, 2), "s", flush=True)
            result = standby.call("publish " + next_signed.read_text(), 30)
            check(result["stage"] == "restarted", "contact failed to install new publication")
            confirm_backup()
            check_publications("match")
            # Verify transport acceptance separately from the visible metadata.
            lab.start("Mac", ["D"], credential=issuer.credentials["Mac"])
            end = time.monotonic() + 10
            while time.monotonic() < end:
                check(not mac_present(), "withdrawn member returned")
                time.sleep(0.25)
            stop(lab.procs["Mac"])
            print("D did not admit Mac for 10s; E rejected rollback", flush=True)
            prove("retained pair on D v2", "relay", 90)
            stop(lab.procs["D"])
            relay = "E"
            standby.call("open")
            wait_for("both retained devices at E v2", both_joined, 60)
            prove("retained pair on E v2", "relay", 90)
            issuer.review({"D": "missing", "E": "match"}, {"E": standby.call("observation")})
        if preview:
            for worker in (c, standby):
                worker.close()
                check(worker.proc.returncode == 0, "Tokyo worker did not stop cleanly")
            wait_for(
                "reviewer fully isolated",
                lambda: (row := b.call("observe"))["size"] == 1
                and row["local"]
                and row["cost"] == "missing"
                and row["hop"] == "-",
                35,
            )
            preview.recover(b)
        return
    first = prove("automatic discovery", "direct", 85)
    if long_recovery:
        c.call("close")
        prove("transport loss", "relay", 45)
        # EasyTier 2.6.4 holds the failed address for 300 s, then retries per peer.
        wait_for("four declined connections", lambda: c.call("state")["disabled"] >= 4, 25)
        c.call("open")
        prove("automatic restoration", "direct", 390, during_recovery=True)

    # Verify both members independently reach E before removing D.
    start_contact("E")

    wait_for("E directly sees both devices", lambda: known_by("E"), 50)
    check(known_by("D"), "members not connected to primary contact")
    stop(lab.procs["D"])
    relay = "E"
    wait_for(
        "only E, B and C remain",
        lambda: known_by("E") and all(local and size == 3 for _, _, size, local in observe()),
        35,
    )
    for label in ("removed primary", "direct after 20s"):
        if label.endswith("20s"):
            time.sleep(20)
        prove(label, "direct", 25)
    c.call("close")
    prove("backup carries traffic", "relay", 45)
    if not long_recovery:
        for worker in (c, b):
            check(worker.call("restart", 24).get("stage") == "restarted", "mesh restart failed")
        wait_for("both members rejoined at E", lambda: known_by("E"), 35)
        prove("member cold start via E only", "relay", 90)

    # Lose both contacts while direct is already unavailable. Final attempt must
    # show the last sample time and must not re-execute or substitute a cache.
    last = prove("before outage", "relay", 25)
    check(last["request_id"] != first["request_id"], "cold query replayed")
    stop(lab.procs["E"])
    wait_for(
        "routes unavailable",
        lambda: all(
            x == "missing" and hop == "-" and local and size == 1 for x, hop, size, local in observe()
        ),
        30,
    )
    failure = b.call("query")
    check(
        failure["result"] == "unreachable"
        and failure["empty"]
        and not failure["fresh"]
        and failure["history"] == last["sampled_at"]
        and failure["request_id"] not in requests
        and c.call("receipt")["request_id"] == last["request_id"],
        "incorrect complete-outage response",
    )
    print("all paths down", failure["request_id"], failure["elapsed_ms"], "ms, history retained", flush=True)
    start_contact("E")
    prove("replacement cold restart, issuer still down", "relay", 75)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--long-recovery", action="store_true", help="also cover the automatic retry after four failures"
    )
    mode.add_argument(
        "--split-relays", action="store_true", help="use a second sandbox on the target host as E"
    )
    mode.add_argument(
        "--preview-binary", type=Path, help="also exercise the pinned UI job during relay replacement"
    )
    mode.add_argument(
        "--verify-contact",
        type=Path,
        help="check signed publications and bidirectional relay replacement with a Linux test verifier",
    )
    mode.add_argument(
        "--native-contacts", type=Path,
        help="two Linux relays with independent verification and zero SSH data forwards",
    )
    parser.add_argument("--source", required=True)
    parser.add_argument("--target", required=True)
    parser.add_argument("--release", required=True)
    parser.add_argument("--mac-preview", type=Path, help="Mac to C via two independent Linux contacts and a fixed preview build")
    parser.add_argument("--mac-direct", action="store_true", help="automatically switch between a direct connection and both relays with unchanged peers")
    parser.add_argument("--deadline", action="store_true", help="require a cutoff and reject late reads in the native trial")
    parser.add_argument("--standby", help="SSH alias of a third host with a dedicated temporary standby")
    parser.add_argument("--standby-dir", help="directory containing the two verified EasyTier programs")
    args = parser.parse_args()
    check(
        re.fullmatch(r"/opt/clusterpilot-releases/[A-Za-z0-9_-]+", args.release), "managed release required"
    )
    check(not args.deadline or args.native_contacts, "--deadline requires --native-contacts")
    aliases = dict(B=args.source, C=args.target)
    if args.standby or args.standby_dir:
        check(args.native_contacts and args.standby and args.standby_dir
              and re.fullmatch(r"/opt/clusterpilot-[a-z0-9-]+", args.standby_dir),
              "use --native-contacts, --standby and --standby-dir together")
        aliases["standby"] = args.standby
    check(not args.mac_direct or args.mac_preview, "use --mac-direct with --mac-preview")
    check(not args.mac_preview or (args.standby and args.native_contacts and args.deadline),
          "Mac preview requires the native three-host trial with cutoffs")
    with ExitStack() as stack:
        directory = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        trial(
            Lab(stack, directory),
            aliases,
            args.release,
            args.long_recovery,
            args.split_relays or bool(args.preview_binary or args.verify_contact),
            args.preview_binary,
            args.verify_contact,
            args.native_contacts,
            args.standby_dir,
            args.deadline,
            args.mac_preview,
            args.mac_direct,
        )
