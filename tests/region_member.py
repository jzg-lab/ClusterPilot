"""Temporary region trial worker, invoked only inside a bounded systemd sandbox.

The transport gate is on the target itself, tied to the source IPv4, and
listens only for the lifetime of the trial. It can drop the direct transport
without changing any host firewall, route, TUN device or installed service.
"""

import asyncio
import base64
import http.client
import secrets
import ssl
import json
import os
from pathlib import Path
import subprocess
import socket
import time
import hashlib
import sys
import tempfile
import traceback
import uuid
from urllib import request, error

LOOP = "127.0.0.1"


def report(**info):
    print(json.dumps(info), flush=True)


def memory_stats():
    try:
        path = next(s[3:] for s in Path("/proc/self/cgroup").read_text().splitlines() if s.startswith("0::"))
        group = Path("/sys/fs/cgroup") / path.lstrip("/")
        counts = dict(line.split() for line in (group / "memory.events").read_text().splitlines())
        return dict(peak_bytes=int((group / "memory.peak").read_text()), oom_kill=int(counts["oom_kill"]))
    except (OSError, StopIteration, KeyError, ValueError):
        return None


def record(log, key=None):
    rows = [json.loads(row) for row in Path(log).read_text().splitlines()]
    result = next(r for r in reversed(rows) if key is None or r["request_id"] == key)
    return reduced(result)


def reduced(result):
    fields = ("request_id", "result", "source", "agent", "node", "action", "sampled_at")
    row = {k: result.get(k) for k in fields}
    row["digest"] = hashlib.sha256(result.get("hostname", "").encode()).hexdigest()
    return row


class Gate:
    def __init__(self, expected, local_port):
        self.expected = expected
        self.local_port = local_port
        self.connections = set()
        self.enabled = True
        self.expected_connections = 0
        self.when_disabled = 0
        self.accepts = 0

    def change(self, value):
        self.enabled = value
        if not value:
            for writer in self.connections:
                writer.close()

    async def accept(self, reader, writer):
        origins = self.expected if isinstance(self.expected, list) else [self.expected]
        if writer.get_extra_info("peername")[0] not in origins:
            writer.close()
            return
        self.expected_connections += 1
        if not self.enabled:
            self.when_disabled += 1
        if not self.enabled or len(self.connections) >= 8:
            writer.close()
            return
        self.connections.add(writer)
        try:
            src, dst = await asyncio.wait_for(asyncio.open_connection(LOOP, self.local_port), 3)
            self.accepts += 1

            async def pump(rx, tx):
                try:
                    while data := await rx.read(65536):
                        tx.write(data)
                        await tx.drain()
                finally:
                    tx.close()

            await asyncio.gather(pump(reader, dst), pump(src, writer), return_exceptions=True)
        except (OSError, asyncio.TimeoutError):
            pass
        finally:
            writer.close()
            self.connections.discard(writer)


def query(cfg):
    url = f"http://{LOOP}:{cfg['controller']}/v1/nodes/C/hostname"
    req = request.Request(url, headers={"Authorization": "Bearer " + cfg["agent"]})
    client = request.build_opener(request.ProxyHandler({}))
    start = time.monotonic()
    try:
        res = client.open(req, timeout=13)
    except error.HTTPError as ex:
        res = ex
    with res:
        value = json.load(res)
    row = record("trial.jsonl", value["request_id"])
    row["elapsed_ms"] = round((time.monotonic() - start) * 1000, 1)
    row["fresh"] = bool(
        value.get("hostname")
        and row["sampled_at"] == value.get("sampled_at")
        and row["digest"] == hashlib.sha256(value["hostname"].encode()).hexdigest()
    )
    row["history"] = value.get("last_success_at")
    row["empty"] = "hostname" not in value and "sampled_at" not in value
    return row


def ask(cfg, *action):
    cli = [cfg["cli"], "-p", f"{LOOP}:{cfg['rpc']}", "-o", "json", *action]
    result = subprocess.run(cli, capture_output=True, timeout=4)
    if result.returncode:
        raise RuntimeError("CLI unavailable")
    return json.loads(result.stdout)


def observe(cfg):
    peers, routes = ask(cfg, "peer"), ask(cfg, "route")
    peer = next((p for p in peers if p["ipv4"] == cfg["other_ip"]), {})
    route = next((r for r in routes if r["hostname"] == cfg["other"]), {})
    return dict(
        cost=peer.get("cost", "missing"),
        hop=route.get("next_hop_hostname", "-"),
        size=len(peers),
        local=any(p["ipv4"] == cfg["ip"] for p in peers),
    )


def verify_contact(*args, data=None, reject=False):
    result = subprocess.run(["./verify-contact", *args], input=data or b"", capture_output=True, timeout=5)
    if reject:
        if result.returncode == 0 or b"version rollback" not in result.stderr:
            raise RuntimeError("old publication was not rejected")
        return
    if result.returncode:
        raise RuntimeError("contact verification failed")
    return json.loads(result.stdout)


def install_verifier(cfg):
    tool = cfg.pop("verifier")
    binary = base64.b64decode(tool["binary"], validate=True)
    if len(binary) > 4 * 1024 * 1024 or hashlib.sha256(binary).hexdigest() != tool["checksum"]:
        raise ValueError("invalid verifier")
    Path("verify-contact").write_bytes(binary)
    Path("verify-contact").chmod(0o700)
    Path("public.key").write_text(tool["issuer"])
    Path("first.signed").write_text(tool["signed"])
    verify_contact("init", "state", cfg["network"], cfg["role"], "public.key", "first.signed")
    verify_contact("check", "state")


def prepare_preview(node, job):
    for field, filename, digest in (
        ("executable", "node-test", job["checksum"]),
        ("manifest", "preview.json", job["revision"]),
    ):
        block = base64.b64decode(job.pop(field), validate=True)
        if len(block) > 8 * 1024 * 1024 or hashlib.sha256(block).hexdigest() != digest:
            raise ValueError("input verification failed")
        Path(filename).write_bytes(block)
    Path("node-test").chmod(0o700)
    Path("out").mkdir(mode=0o700)
    Path("out/.test-hold").touch()
    Path("submit").write_text(job["submit"])
    Path("review").write_text(job["review"])
    node["preview"] = dict(manifest_file="preview.json", sha256=job["revision"], spool="out")
    node["callers"].extend(
        [
            dict(source="Mac", agent="build", token_file="submit", preview_submit=True),
            dict(source=job.get("review_source", "B"), agent="review", token_file="review", preview_read=True),
        ]
    )


def save_archive(path, data):
    with path.open("xb") as out:
        out.write(data)
        out.flush()
        os.fsync(out.fileno())
    fd = os.open(path.parent, os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def recover():
    # Read in a new interpreter after both Tokyo workers have exited. No HTTP client or token.
    checker = """
import hashlib,json
from pathlib import Path
receipt = json.loads(Path('receipt.json').read_bytes())
output = Path('output.html').read_bytes()
digest = hashlib.sha256(output).hexdigest()
if digest != receipt['sha256'] or len(output) != receipt['size']:
    raise ValueError('archive corrupt')
print(json.dumps(dict(task=receipt['task_id'], accepted=receipt['accepted_request_id'], sha256=digest)))
"""
    result = subprocess.run(
        [sys.executable, "-I", "-c", checker],
        cwd="archive",
        capture_output=True,
        timeout=6,
        check=True,
        stdin=subprocess.DEVNULL,
        env={},
    )
    return json.loads(result.stdout)


def read_preview(cfg, download):
    class LocalConnection(http.client.HTTPSConnection):
        def connect(self):
            raw = socket.create_connection((LOOP, self.port), timeout=self.timeout)
            self.sock = self._context.wrap_socket(raw, server_hostname=self.host)

    job = cfg["job"]
    req = secrets.token_hex(16)
    ctx = ssl.create_default_context(cafile="tls.pem")
    client = LocalConnection("trial-c.invalid", cfg["forward"], context=ctx, timeout=20)
    try:
        path = "/v1/preview/" + job["task"] + ("/artifact" if download else "")
        client.request("GET", path, headers={"Authorization": "Bearer " + job["review"], "X-Request-ID": req})
        response = client.getresponse()
        data = response.read(4 * 1024 * 1024 + 1)
        if response.status != 200 or response.getheader("X-Request-ID") != req or len(data) > 4 * 1024 * 1024:
            raise ValueError("bad status or size")
        if download:
            if response.getheader("Content-Type") != "application/octet-stream":
                raise ValueError("unexpected download type")
            archive = Path("archive")
            receipt = json.loads((archive / "receipt.json").read_bytes())
            if receipt["size"] != len(data) or receipt["sha256"] != hashlib.sha256(data).hexdigest():
                raise ValueError("archive digest mismatch")
            save_archive(archive / "output.html", data)
            return dict(request=req, payload=base64.b64encode(data).decode())
        value = json.loads(data)
        receipt = value["receipt"]
        if value["request_id"] != req or receipt["task_id"] != job["task"]:
            raise ValueError("preview receipt mismatch")
        if receipt["state"] == "done":
            Path("archive").mkdir(mode=0o700)
            save_archive(Path("archive/receipt.json"), json.dumps(receipt).encode())
        return dict(request=req, receipt=receipt)
    finally:
        client.close()


async def run():
    if os.geteuid() == 0 or os.getenv("ET_NETWORK_SECRET"):
        raise RuntimeError("requires isolated worker")
    cfg = json.loads(sys.stdin.readline())
    dest = cfg["role"] == "C"
    contact = cfg["role"] in ("D", "E") or (cfg["role"] == "B" and cfg.get("trial_primary"))
    forwarding = cfg.get("forward_only", False)
    if forwarding:
        if (not contact or cfg["role"] not in ("B", "D") or not cfg["network"].startswith("cp-lab-")
                or not cfg.get("native") or not cfg["split"]
                or any(k in cfg for k in ("network_secret", "local_key", "verifier", "projection",
                                           "credential", "tls_key", "service", "app", "job", "pair", "device"))):
            raise ValueError("relay must have no group or service identity")
    device = cfg.get("device")
    if device and (not dest or "pair" not in cfg or not cfg.get("split")
                   or not cfg["network"].startswith("cp-lab-") or cfg.get("job")):
        raise ValueError("only isolated target can enroll")
    verifying = contact and "verifier" in cfg
    programs = []
    os.umask(0o077)
    with tempfile.TemporaryDirectory() as tmp:
        os.chdir(tmp)

        def launch(args, *, device_log=False, **env):
            fresh = {k: v for k, v in os.environ.items() if not k.startswith("ET_")}
            with open("device-events" if device_log else os.devnull, "ab") as errors:
                proc = subprocess.Popen(
                    args,
                    env={**fresh, "HOME": tmp, **env},
                    stdin=subprocess.DEVNULL,
                    stdout=subprocess.DEVNULL,
                    stderr=errors,
                )
            programs.append(proc)

        if device:
            def action(*command, reject=False):
                run = subprocess.run([device["program"], *command], capture_output=True, timeout=8)
                if reject:
                    if run.returncode != 1 or b"older version" not in run.stderr:
                        raise RuntimeError("old roster was not rejected")
                    return dict(stage="rejected")
                if run.returncode:
                    raise RuntimeError("device verification failed")
                return json.loads(run.stdout)

            Path("root.pub").write_text(device["public"])
            action("enroll", "device", cfg["network"], "C", "root.pub")
            Path("bridge.json").write_text(json.dumps(dict(
                client=False, route=dict(source="Mac", target="C", service="node-read-v1"),
                listen=cfg["target"], upstream=device["app_port"])))
            guard = [device["program"], "serve", "device", "bridge.json"]
            launch(guard, device_log=True)

        gate = Gate(cfg.get("direct_origin",cfg["remote"]), cfg["listener"])
        local_gate = Gate(cfg.get("second_origin", LOOP), cfg["listener"]) if contact else None
        server = local_server = None
        try:
            Path("trial.toml").write_text(f'instance_id = "{uuid.uuid4()}"\n')
            args = [
                cfg["core"],
                "-c",
                tmp + "/trial.toml",
                "--network-name",
                cfg["network"],
                "--instance-name",
                cfg["network"],
                "--console-log-level",
                "error",
                "--bind-device",
                "false",
                "--hostname",
                cfg["role"],
                "--no-tun",
                "--secure-mode",
                "true",
                "--private-mode",
                "true",
                "--disable-ipv6",
                "--disable-upnp",
                "--disable-tcp-hole-punching",
                "--disable-udp-hole-punching",
                "--disable-kcp-input",
                "--disable-quic-input",
                "--stun-servers",
                "--stun-servers-v6",
                "--accept-dns",
                "false",
                "--rpc-portal",
                f"{LOOP}:{cfg['rpc']}",
                "--ipv4",
                cfg["ip"] + "/24",
                "--tcp-whitelist",
                str(cfg["target"]),
                "--listeners",
                f"tcp://{LOOP}:{cfg['listener']}",
            ]
            if cfg.get("split"):
                args.append("--disable-p2p")
            if contact:
                # A contact admits one local member and its authorized remote counterpart.
                if cfg.get("native"):
                    # The host's bound interface can differ from its public NAT address.
                    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as route:
                        route.connect((cfg["remote"], 11010))
                        cfg["own"] = route.getsockname()[0]
                gate.change(False)
                local_gate.change(False)
                server = await asyncio.start_server(gate.accept, cfg["own"], 0)
                bind = cfg["own"] if "second_origin" in cfg else LOOP
                local_server = await asyncio.start_server(local_gate.accept, bind, 0)
                port = server.sockets[0].getsockname()[1]
                local_port = local_server.sockets[0].getsockname()[1]
                if forwarding:
                    # One disposable, untrusted relay. Never issue credentials
                    # and do not join the target network or access its TUN.
                    args[args.index("--network-name") + 1] = "foreign-" + uuid.uuid4().hex
                    args[args.index("--private-mode") + 1] = "false"
                    start = args.index("--ipv4")
                    del args[start:start + 4]
                    args += ["--relay-network-whitelist", cfg["network"],
                             "--foreign-relay-bps-limit", "1048576", "--disable-relay-kcp"]
                    identity = dict(ET_NETWORK_SECRET=os.urandom(32).hex())
                elif verifying:
                    install_verifier(cfg)
                    members = "state/members.json"
                else:
                    Path("members.json").write_text(cfg["projection"])
                    members = "members.json"
                if not forwarding:
                    args += ["--credential-file", str(Path.cwd() / members)]
                    identity = dict(
                        ET_NETWORK_SECRET=cfg["network_secret"], ET_LOCAL_PRIVATE_KEY=cfg["local_key"]
                    )
            else:
                if "pair" in cfg:
                    task_trial = (cfg.get("task_exit") in ("relay", "source") and cfg.get("job")
                                  and cfg.get("handover") and not device and cfg.get("caller") == "Mac"
                                  and cfg["job"].get("review_source") == "Mac")
                    if (not dest or not cfg["network"].startswith("cp-lab-") or "credential" in cfg
                            or (cfg.get("job") and not task_trial) or not cfg.get("split")
                            or len(cfg.get("native", [])) != (2 if (device and cfg.get("handover")) or task_trial else 1)):
                        raise ValueError("disposable pair only")
                    identity = dict(ET_NETWORK_SECRET=cfg["pair"]["secret"],
                                    ET_LOCAL_PRIVATE_KEY=cfg["pair"]["key"])
                    args += ["--credential-file", str(Path.cwd() / "isolated-members.json")]
                else:
                    identity = dict(ET_CREDENTIAL=cfg["credential"])
                args += ["--peers", *(f"tcp://{LOOP}:{p}" for p in cfg["contacts"].values())]
                if cfg.get("native"):
                    args.extend(cfg["native"])
                elif cfg.get("split"):
                    args.append(cfg["standby"])
                Path("tls.pem").write_text(cfg["pem"])
                Path("service").write_text(cfg["service"])
            if dest:
                if not cfg.get("split"):
                    local_ip = cfg["own"]
                    if cfg.get("direct_origin"):
                        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as route:
                            route.connect((cfg["direct_origin"], 11010))
                            local_ip = route.getsockname()[0]
                    server = await asyncio.start_server(gate.accept, local_ip, 0)
                    port = server.sockets[0].getsockname()[1]
                    args += ["--mapped-listeners", f"tcp://{cfg['own']}:{port}"]
                Path("tls.key").write_text(cfg["tls_key"])
                node = dict(
                    listen=f"{LOOP}:{device['app_port'] if device else cfg['target']}",
                    audit_file="trial.jsonl",
                    cert_file="tls.pem",
                    key_file="tls.key",
                    node="C",
                    version=1,
                    callers=[dict(source=cfg.get("caller","B"), agent="observer", token_file="service", read_hostname=True)],
                )
                if cfg.get("deadline"):
                    node["callers"][0]["require_deadline"] = True
                Path("test.json").write_text(json.dumps(node))
                if cfg.get("job"):
                    prepare_preview(node, cfg["job"])
                    Path("test.json").write_text(json.dumps(node))
                launch(["./node-test" if cfg.get("job") else cfg["app"], "test.json"])
            elif not contact:
                args += [
                    "--port-forward",
                    f"tcp://{LOOP}:{cfg['forward']}/{cfg['target_ip']}:{cfg['target']}",
                ]
                Path("agent").write_text(cfg["agent"])
                source = dict(
                    listen=f"{LOOP}:{cfg['controller']}",
                    source="B",
                    audit_file="trial.jsonl",
                    agents=dict(observer=dict(token_file="agent", nodes=["C"])),
                    nodes=dict(
                        C=dict(
                            endpoint=f"https://trial-c.invalid:{cfg['forward']}",
                            private_ip=LOOP,
                            ca_file="tls.pem",
                            agent_token_files=dict(observer="service"),
                        )
                    ),
                )
                Path("test.json").write_text(json.dumps(source))
                launch([cfg["app"], "controller", "test.json"])
            launch(args, **identity)

            def listening(port):
                try:
                    with socket.create_connection((LOOP, port), timeout=2):
                        return True
                except OSError:
                    return False

            def ready():
                if not (listening(cfg["rpc"]) and listening(cfg["listener"])):
                    return False
                if device and not listening(device["app_port"]):
                    return False
                if not contact and not listening(cfg["target" if dest else "controller"]):
                    return False
                try:
                    return bool(ask(cfg, "node"))
                except (RuntimeError, subprocess.TimeoutExpired):
                    return False

            for _ in range(60):
                if any(p.poll() is not None for p in programs) or ready():
                    break
                await asyncio.sleep(0.2)
            if not ready() or any(p.poll() is not None for p in programs):
                report(stage="failed", status=[p.poll() for p in programs])
                return
            if contact:
                report(
                    stage="ready",
                    contact=True,
                    rpc=True,
                    app=listening(cfg["listener"]),
                    port=port,
                    local_port=local_port,
                )
            else:
                report(
                    stage="ready",
                    contact=bool(cfg.get("native")) or (
                        bool(cfg["contacts"]) and all(listening(p) for p in cfg["contacts"].values())
                    ),
                    rpc=True,
                    app=listening(cfg["target" if dest else "controller"]),
                )
            while True:
                message = (await asyncio.to_thread(sys.stdin.readline)).strip()
                if not message or message == "exit":
                    break
                if any(p.poll() is not None for p in programs):
                    raise RuntimeError("process exited")
                if device and message == "device-key":
                    report(public=Path("device/public.key").read_text())
                elif device and message.startswith("device-apply "):
                    Path("incoming.signed").write_text(message.split(" ", 1)[1])
                    report(**action("apply", "device", "incoming.signed"))
                elif device and message.startswith("device-replay "):
                    Path("incoming.signed").write_text(message.split(" ", 1)[1])
                    report(**action("apply", "device", "incoming.signed", reject=True))
                elif device and message == "device-check":
                    state = action("check", "device")
                    state["rejected"] = Path("device-events").read_text().splitlines().count("device route unavailable")
                    report(**state)
                elif forwarding and message == "members":
                    current = await asyncio.to_thread(ask, cfg, "credential", "list")
                    report(empty=current["credentials"] == [])
                elif contact and message == "members":
                    report(**await asyncio.to_thread(ask, cfg, "credential", "list"))
                elif verifying and message == "observation":
                    current = await asyncio.to_thread(ask, cfg, "credential", "list")
                    report(**verify_contact("observe", "state", data=json.dumps(current).encode()))
                elif contact and message == "links":
                    peers = await asyncio.to_thread(ask, cfg, "peer")
                    linked = {p["ipv4"] for p in peers if p["cost"] == "p2p"}
                    report(
                        ready=set(cfg["expected"]).issubset(linked),
                        joined=[ip in linked for ip in cfg["expected"]],
                        attempts=gate.expected_connections,
                        active=len(gate.connections),
                        local_active=len(local_gate.connections),
                    )
                elif message == "observe" and not contact:
                    report(**await asyncio.to_thread(observe, cfg))
                elif dest and "pair" in cfg and message == "withdraw":
                    # Test-only local operator revokes a service grant while
                    # retaining the pair transport and the caller's old directory.
                    original = programs.pop()
                    service = programs.pop()
                    service.terminate()
                    service.wait(timeout=5)
                    node["version"] += 1
                    node["callers"][0]["read_hostname"] = False
                    Path("test.json").write_text(json.dumps(node))
                    launch([cfg["app"], "test.json"])
                    programs.append(original)
                    for _ in range(60):
                        if ready():
                            break
                        await asyncio.sleep(0.2)
                    report(stage="withdrawn" if ready() else "failed", version=node["version"])
                elif message in ("restart", "cold") or (verifying and message.startswith("publish ")):
                    if message == "cold" and contact:
                        raise ValueError("cold only applies to members")
                    if message.startswith("publish "):
                        if gate.enabled or local_gate.enabled:
                            raise RuntimeError("contact still open")
                        Path("next.signed").write_text(message.split(" ", 1)[1])
                    proc = programs.pop()
                    proc.terminate()
                    proc.wait(timeout=5)
                    if message == "cold":
                        service = programs.pop()
                        service.terminate()
                        service.wait(timeout=5)
                        if device:
                            proc = programs.pop()
                            proc.terminate()
                            proc.wait(timeout=5)
                            launch(guard, device_log=True)
                        launch(["./node-test" if dest and cfg.get("job") else cfg["app"], *([] if dest else ["controller"]), "test.json"])
                    if verifying:
                        if message != "restart":
                            verify_contact("apply", "state", "next.signed")
                            verify_contact("apply", "state", "first.signed", reject=True)
                        verify_contact("render", "state")
                        verify_contact("check", "state")
                    launch(args, **identity)
                    for _ in range(60):
                        if ready():
                            break
                        await asyncio.sleep(0.2)
                    report(stage="restarted" if ready() else "failed")
                elif (dest or contact) and message in ("open", "close", "state"):
                    if message != "state":
                        gate.change(message == "open")
                        if local_gate:
                            local_gate.change(message == "open")
                    report(
                        enabled=gate.enabled,
                        accepts=gate.accepts,
                        active=len(gate.connections),
                        expected=gate.expected_connections,
                        disabled=gate.when_disabled,
                    )
                elif dest and cfg.get("job") and message == "release":
                    receipt = json.loads((Path("out") / (cfg["job"]["task"] + ".json")).read_text())
                    active = receipt["state"] == "running"
                    stamp = int(time.time() * 1000)
                    if active:
                        Path("out/.test-hold").unlink()
                    report(running=active, at=stamp)
                elif dest and cfg.get("job") and cfg.get("task_exit") == "source" and message == "terminal":
                    receipt = json.loads((Path("out") / (cfg["job"]["task"] + ".json")).read_text())
                    report(finished_ms=receipt["finished_ms"] if receipt["state"] == "done" else None)
                elif dest and cfg.get("job") and message == "evidence":
                    rows = map(json.loads, Path("trial.jsonl").read_text().splitlines())
                    fields = ("request_id", "source", "agent", "action", "result")
                    report(
                        entries=[
                            {k: r[k] for k in fields} for r in rows if r.get("task_id") == cfg["job"]["task"]
                        ],
                        receipts=len(list(Path("out").glob("*.json"))),
                    )
                elif not dest and cfg.get("job") and message in ("progress", "download"):
                    report(**await asyncio.to_thread(read_preview, cfg, message == "download"))
                elif not dest and cfg.get("job") and message == "recover":
                    report(**await asyncio.to_thread(recover))
                elif dest and message == "receipt":
                    report(**record("trial.jsonl"))
                elif dest and message == "receipts":
                    entries = Path("trial.jsonl").read_text().splitlines()
                    report(rows=[reduced(json.loads(line)) for line in entries])
                elif not dest and not contact and message == "query":
                    report(**await asyncio.to_thread(query, cfg))
                else:
                    raise ValueError("unexpected step")
        finally:
            gate.change(False)
            if local_server:
                local_gate.change(False)
                local_server.close()
                await local_server.wait_closed()
            if server:
                server.close()
                await server.wait_closed()
            for proc in reversed(programs):
                if proc.poll() is None:
                    proc.terminate()
                    try:
                        proc.wait(timeout=2)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait()
            os.chdir("/")
    report(stage="clean", memory=memory_stats())


if __name__ == "__main__":
    try:
        asyncio.run(run())
    except Exception as exc:
        report(stage="error", category=f"{type(exc).__name__} in {traceback.extract_tb(exc.__traceback__)[-1].lineno}")
        raise SystemExit(1)
