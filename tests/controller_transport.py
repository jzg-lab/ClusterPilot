"""Probe the Rust controller's pre-request TLS setup and one-send boundary."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from datetime import datetime, timezone
from http.client import HTTPConnection
from pathlib import Path
import argparse
from collections import Counter
import json
import resource
import secrets
import select
import socket
import ssl
import statistics
import subprocess
import tempfile
import time

from easytier_lab import Lab, LOOP, check, wait_for, stop
from local_tls import make_identity


def run(root, stack, args):
    cert, key, ca = make_identity(root, "lab.invalid")
    tokens = {x: secrets.token_hex(32) for x in ("client", "service")}
    for name in tokens:
        (root/name).write_text(tokens[name])
    membership = root/"member.json"

    def enroll():
        membership.write_text(json.dumps(dict(node="Studio", hostname="lab.invalid",
                                              trust_digest="a"*64, request_id=secrets.token_hex(16))))
    enroll()
    target = stack.enter_context(socket.socket())
    if not args.path:
        target.bind((LOOP, 0))
        dest = target.getsockname()[1]
        with socket.socket() as available:
            available.bind((LOOP, 0))
            port = available.getsockname()[1]
        target.listen()
        target.settimeout(4)
    else:
        lab = Lab(stack, root, nodes=("Mac", "C", "B"))
        dest, port = lab.target, lab.local
        relay = args.path == "relay"
        if relay:
            lab.start("B")
        lab.start("C", ["B"] if relay else [])
        lab.start("Mac", ["B" if relay else "C"])
        wait_for("network", lambda: lab.path_ready("B" if relay else "DIRECT"))
        config = dict(listen=f"{LOOP}:{dest}", audit_file="node.log", node="Studio",
                      cert_file=str(cert), key_file=str(key), version=1,
                      callers=[dict(source="Mac", agent="builder", token_file="service",
                                    require_deadline=True, read_resources=True)])
        if args.legacy_hostname:
            config = dict(listen=config["listen"], audit_file="node.log", cert_file=str(cert),
                          key_file=str(key), token_file="service")
        (root/"node.json").write_text(json.dumps(config))
        proc = subprocess.Popen([args.node, "node", "node.json"], cwd=root,
                                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
        stack.callback(stop, proc)
        def target_ready():
            check(proc.poll() is None, "node exited")
            with socket.create_connection((LOOP, dest), timeout=1):
                return True

        wait_for("target", target_ready)
        dest = lab.forward
    client = dict(listen=f"{LOOP}:{port}", audit_file="controller.log", source="Mac",
                  agents={"builder": dict(token_file="client", resource_nodes=["Studio"], nodes=["Studio"])},
                  nodes={"Studio": dict(endpoint=f"https://lab.invalid:{dest}", private_ip=LOOP, ca_file=str(ca),
                                        membership_file=str(membership), discard_idle_before_read=not args.reuse,
                                        agent_token_files=dict(builder="service"))})
    if args.legacy_hostname:
        client.pop("source")
        client["agents"] = {"management": dict(token_file="client", nodes=["Studio"])}
        client["nodes"]["Studio"].pop("agent_token_files")
        client["nodes"]["Studio"]["token_file"] = "service"
    (root/"controller.json").write_text(json.dumps(client))
    proc = subprocess.Popen([args.controller, "controller", "controller.json"], cwd=root,
                            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
    stack.callback(stop, proc)

    def listening():
        check(proc.poll() is None, "controller exited")
        with socket.create_connection((LOOP, port), timeout=1):
            return True

    wait_for("controller", listening)
    def get():
        h = HTTPConnection(LOOP, port, timeout=12)
        try:
            h.request("GET", "/v1/nodes/Studio/" + ("resources" if args.path and not args.legacy_hostname else "hostname"),
                      headers={"Authorization": "Bearer " + tokens["client"]})
            response = h.getresponse()
            return response.status, json.loads(response.read())
        finally:
            h.close()

    if args.path:
        completed, slow, errors, durations = set(), 0, [], []
        start = time.monotonic()
        for i in range(args.count):
            begin = time.monotonic()
            code, reply = get()
            durations.append((time.monotonic() - begin)*1000)
            slow += int(durations[-1] >= 300)
            if code != 200:
                if not errors and Path("/proc/self/fd").is_dir():
                    observed = {role: len(list(Path(f"/proc/{p.pid}/fd").iterdir()))
                                for role, p in {"controller":proc, **lab.procs}.items()}
                    print("first failure", i+1, "lab fd counts", observed, "soft limit",
                          resource.getrlimit(resource.RLIMIT_NOFILE)[0], flush=True)
                errors.append(code)
            else:
                check(reply["request_id"] not in completed and reply["hostname" if args.legacy_hostname else "resources"],
                      "missing or duplicate sample")
                completed.add(reply["request_id"])
        elapsed = time.monotonic() - start
        journal = [json.loads(row) for row in (root/"controller.log").read_text().splitlines()]
        records = [json.loads(row) for row in (root/"node.log").read_text().splitlines()]
        if errors:
            print("error counts", dict(Counter(errors)), "failure stages",
                  dict(Counter((r["result"], r.get("failure_phase")) for r in journal if r["result"] != "ok")),
                  flush=True)
        print(args.path, "pooled controller reads" if args.reuse else "fresh controller reads",
              len(completed), "failed", len(errors),
              ">=300ms", slow, "source", len(journal), "target", len(records),
              "p50_ms", round(statistics.median(durations), 2),
              "p95_ms", round(sorted(durations)[(95*len(durations)-1)//100], 2),
              "max_ms", round(max(durations), 2),
              "requests_per_second", round(args.count/elapsed, 2), flush=True)
        for entries in (journal, records):
            check(len(entries) == args.count and {r["request_id"] for r in entries} == completed
                  and all(r["result"] == "ok" for r in entries),
                  "missing or repeated request")
        if args.legacy_hostname:
            check(all(r["source"] == "A" and r["agent"] == "management" for r in journal), "wrong caller")
        else:
            check(all(r["source"] == "Mac" and r["agent"] == "builder" for r in journal+records),
                  "wrong caller")
        check(lab.path_ready("B" if relay else "DIRECT"), "lost path")
        return

    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(cert, key)
    pool = stack.enter_context(ThreadPoolExecutor(max_workers=1))

    def accept():
        s = target.accept()[0]
        s.settimeout(3)
        return s

    def request(conn):
        data = b""
        while b"\r\n\r\n" not in data:
            chunk = conn.recv(4096)
            check(chunk and len(data) < 8192, "incomplete HTTP request")
            data += chunk
        check(data.startswith(b"GET /v1/hostname HTTP/1.1") and tokens["service"].encode() in data,
              "wrong endpoint or identity")
        return next(line.split(b":", 1)[1].strip().decode() for line in data.splitlines()
                    if line.lower().startswith(b"x-request-id:"))

    def quiet():
        check(not select.select([target], [], [], .45)[0], "unexpected extra dial")

    def respond(conn, rid, close=True):
        body = json.dumps(dict(request_id=rid, hostname="studio",
                               sampled_at=datetime.now(timezone.utc).isoformat())).encode()
        conn.sendall(b"HTTP/1.1 200 OK\r\n" + (b"Connection: close\r\n" if close else b"")
                     + b"Content-Type: application/json\r\nContent-Length: "
                     + str(len(body)).encode()+b"\r\n\r\n"+body)

    if args.reuse:
        # A second read on the same enrollment should reuse the verified stream.
        pending = pool.submit(get)
        with ctx.wrap_socket(accept(), server_side=True) as channel:
            ids = set()
            for i in range(60):
                if i:
                    pending = pool.submit(get)
                rid = request(channel)
                check(rid not in ids, "repeated id")
                ids.add(rid)
                respond(channel, rid, close=False)
                check(pending.result()[0] == 200, "pooled read failed")
            quiet()
            enroll()
            pending = pool.submit(get)
            with ctx.wrap_socket(accept(), server_side=True) as replacement:
                rid = request(replacement)
                respond(replacement, rid)
                check(pending.result()[0] == 200, "replacement read failed")
            check(not channel.recv(1), "stale enrollment reused")
        print("60 reads reused one TLS stream, re-enrollment required a new stream")
        return

    for stalled in (1, 2):
        pending = pool.submit(get)
        with ExitStack() as channels:
            paused = [channels.enter_context(accept()) for _ in range(stalled)]
            alternate = channels.enter_context(ctx.wrap_socket(accept(), server_side=True))
            rid = request(alternate)
            respond(alternate, rid)
            code, result = pending.result()
            check(code == 200 and result["request_id"] == rid, "stalled setup failed")
            for sock in paused:
                # Only a client hello, then EOF without an application frame.
                data = sock.recv(16384)
                check(data[:1] == b"\x16" and not sock.recv(1), "unused handshake not dropped")
        quiet()
    # All three handshakes stall. Only the original request budget is available.
    start = time.monotonic()
    pending = pool.submit(get)
    with ExitStack() as channels:
        paused = [channels.enter_context(accept()) for _ in range(3)]
        check(pending.result()[0] == 502 and 7.5 <= time.monotonic() - start < 10,
              "stalled setup exceeded the original deadline or returned early")
        for sock in paused:
            check(sock.recv(16384)[:1] == b"\x16" and not sock.recv(1),
                  "application data on timed-out stream")
        quiet()
    pending = pool.submit(get)
    with ctx.wrap_socket(accept(), server_side=True) as uncertain:
        request(uncertain)
    check(pending.result()[0] == 502, "uncertain reply accepted")
    quiet()
    pending = pool.submit(get)
    with accept():
        membership.unlink()
        check(pending.result()[0] == 502, "revoked during handshake")
    quiet()
    enroll()
    pending = pool.submit(get)
    with accept():
        enroll()
        check(pending.result()[0] == 502, "stale enrollment accepted")
    quiet()
    other_cert, other_key, _ = make_identity(root/"untrusted", "lab.invalid")
    invalid = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    invalid.load_cert_chain(other_cert, other_key)
    pending = pool.submit(get)
    with accept() as conn:
        try:
            invalid.wrap_socket(conn, server_side=True).close()
            raise RuntimeError("untrusted certificate accepted")
        except ssl.SSLError:
            pass
    status, reply = pending.result()
    check(status == 502 and reply["error"] == "node_identity_error", "wrong TLS error")
    quiet()
    logs = [json.loads(row) for row in (root/"controller.log").read_text().splitlines()]
    check(len(logs) == 7 and logs[2]["failure_phase"] == "transport_timeout", "unexpected timeout or audit count")
    print("stalled setups recovered or timed out within one budget, no replay after lost reply, removal, identity change or TLS error", rid)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("controller", type=Path)
    parser.add_argument("--path", choices=["direct", "relay"])
    parser.add_argument("--node", type=Path)
    parser.add_argument("--count", type=int, default=400)
    parser.add_argument("--reuse", action="store_true", help="use the default verified connection pool")
    parser.add_argument("--legacy-hostname", action="store_true",
                        help="old A/management target contract, hostname only")
    opts = parser.parse_args()
    opts.controller = opts.controller.resolve(strict=True)
    if opts.legacy_hostname and not opts.path:
        parser.error("--legacy-hostname requires an isolated path")
    if opts.path:
        if not opts.node or not 1 <= opts.count <= 2000:
            parser.error("supply --node and 1..2000 reads")
        opts.node = opts.node.resolve(strict=True)
    with tempfile.TemporaryDirectory() as work, ExitStack() as cleanup:
        run(Path(work), cleanup, opts)
