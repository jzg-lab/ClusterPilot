"""Opt-in, isolated EasyTier lab. No TUN, system routing, live credentials or remote peers."""
import base64
import http.client
import ssl
import json
import uuid
import os
import secrets
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path
from contextlib import ExitStack

ROOT = Path(__file__).resolve().parents[1]
LOOP = "127.0.0.1"
IDS = ["B", "D", "Mac", "C", "Watch", "E", "Peer", "F"]


def check(ok, message):
    if not ok:
        raise RuntimeError(message)


def wait_for(label, operation, seconds=25):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        try:
            answer = operation()
            if answer:
                return answer
        except (ConnectionError, socket.timeout, subprocess.TimeoutExpired):
            pass
        time.sleep(.15)
    raise TimeoutError(label)


def stop(proc):
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


class Lab:
    def __init__(self, stack, directory, *, nodes=IDS, origin="Mac", dest="C"):
        self.stack = stack
        self.directory = directory
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("ET_")}
        self.network = "cp-lab-" + secrets.token_hex(8)
        self.secret = secrets.token_hex(32)
        self.core = str(Path(os.environ["EASYTIER_BIN"]).resolve() / "easytier-core")
        self.cli = str(Path(self.core).with_name("easytier-cli"))
        self.origin, self.dest = origin, dest
        self.keys = {n: base64.b64encode(secrets.token_bytes(32)).decode() for n in nodes}
        self.instances = {n: str(uuid.uuid4()) for n in nodes}
        self.procs = {}
        self.ports = set()
        self.rpc = {n: self.port() for n in nodes}
        self.url = {n: f"tcp://{LOOP}:{self.port()}" for n in nodes}
        self.ip = {n: f"10.245.77.{i}" for i, n in enumerate(nodes, start=1)}
        self.local, self.forward, self.target, self.watch = (self.port() for _ in range(4))
        self.forwards = {origin: (self.forward, dest, self.target)}
        if "Watch" in self.ip:
            self.forwards["Watch"] = (self.watch, dest, self.target)
        self.listening = {dest: self.target}

    def port(self):
        while True:
            with socket.socket() as sock:
                sock.bind((LOOP, 0))
                port = sock.getsockname()[1]
            if port not in self.ports:
                self.ports.add(port)
                return port

    def spawn(self, key, args, **env):
        if key in self.procs:
            stop(self.procs[key])
        p = subprocess.Popen(args, cwd=self.directory, env={**self.env, **env},
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.procs[key] = p
        self.stack.callback(stop, p)

    def ask(self, n, *args):
        check(self.procs[n].poll() is None, f"{n} exited")
        proc = subprocess.run([self.cli, "-p", f"{LOOP}:{self.rpc[n]}", "-o", "json", *args],
                              capture_output=True, timeout=3, env=self.env, cwd=self.directory)
        if proc.returncode:
            raise ConnectionError(n + " RPC unavailable")
        return json.loads(proc.stdout)

    def start(self, n, peers=(), auto=False, credential=None, member_file=None, *, outbound_only=False):
        cfg = self.directory / (n + ".toml")
        cfg.write_text('instance_id = "' + self.instances[n] + '"\n')
        args = [self.core, "-c", str(cfg), "--network-name", self.network, "--instance-name", "cp-lab-" + n,
                "--hostname", n, "--no-tun", "--secure-mode", "true", "--private-mode", "true",
                "--disable-upnp", "--disable-udp-hole-punching", "--disable-tcp-hole-punching",
                "--disable-ipv6", "--stun-servers", "--stun-servers-v6", "--accept-dns", "false",
                "--rpc-portal", f"{LOOP}:{self.rpc[n]}", "--ipv4", self.ip[n] + "/24",
                "--tcp-whitelist", str(self.listening.get(n, self.target))]
        args += ["--no-listener"] if outbound_only else ["--listeners", self.url[n]]
        if auto:
            args += ["--mapped-listeners", self.url[n]]
        else:
            args += ["--disable-p2p"]
        if credential is None or member_file is not None:
            args += ["--credential-file", str(member_file or self.directory / (n + "-lab-credentials.json"))]
        if peers:
            args += ["--peers", *(self.url[x] for x in peers)]
        if n in self.forwards:
            port, dest, target = self.forwards[n]
            args += ["--port-forward", f"tcp://{LOOP}:{port}/{self.ip[dest]}:{target}"]
        self.spawn(n, args, **({"ET_CREDENTIAL": credential} if credential else {"ET_NETWORK_SECRET": self.secret, "ET_LOCAL_PRIVATE_KEY": self.keys[n]}))
        wait_for(n + " startup", lambda: self.ask(n, "node"), 8)

    def wait_for_forward(self, member, relay, domain, certificate, timeout=25):
        """Verify a member's own route and TLS listener before sending any job request."""
        port, dest, _ = self.forwards[member]
        context = ssl.create_default_context(cafile=str(certificate))

        def ready():
            if not any(p["ipv4"] == self.ip[dest] and p["cost"] == "relay(2)"
                       for p in self.ask(member, "peer")):
                return False
            if not any(r["hostname"] == dest and r["next_hop_hostname"] == relay
                       for r in self.ask(member, "route")):
                return False
            conn = LocalTLS(domain, port, context=context, timeout=3)
            try:
                conn.connect()
                return True
            except ssl.SSLEOFError:
                return False
            finally:
                conn.close()

        wait_for(f"{member} TLS to {dest} via {relay}", ready, timeout)

    def paths(self):
        def cost(n, other):
            return next((p["cost"] for p in self.ask(n, "peer") if p["ipv4"] == self.ip[other]), None)
        return cost(self.origin, self.dest), cost(self.dest, self.origin)

    def launch_apps(self, task_mode=False, target_ip=LOOP, dial_ip=LOOP, legacy_target=False,
                    origin=None, dest=None, discard_idle=False, allow_hostname=True):
        d = self.directory
        self.origin = origin = origin or self.origin
        self.dest = dest = dest or self.dest
        self.domain = f"cp-{dest.lower()}.invalid"
        def put(name, data):
            path = d / name
            path.write_text(data if isinstance(data, str) else json.dumps(data))
            path.chmod(0o600)
            return str(path)
        self.agent = secrets.token_hex(32)
        self.token_file = put("agent", self.agent)
        self.mac_service = secrets.token_hex(32)
        self.watch_service = secrets.token_hex(32)
        service = put("target-identity", self.mac_service)
        watcher = put("watch-identity", self.watch_service)
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                        "-subj", "/CN=" + self.domain, "-addext", "subjectAltName=DNS:" + self.domain,
                        "-keyout", "test.key", "-out", "test.pem"], check=True, cwd=d, capture_output=True)
        node = dict(listen=f"{target_ip}:{self.target}", cert_file="test.pem", key_file="test.key",
                    audit_file="rust.jsonl", node=dest, version=1,
                    callers=[dict(source=origin, agent="build", token_file=service, read_hostname=allow_hostname)])
        if task_mode:
            node["lab_task_dir"] = "receipts"
            node["callers"][0]["lab_submit"] = True
            node["callers"].append(dict(source="Watch", agent="review", token_file=watcher, lab_read=True))
        if legacy_target:
            node = {k: node[k] for k in ("listen", "cert_file", "key_file", "audit_file")}
            node["audit_file"] = "target.jsonl"
            node["token_file"] = service
        self.node_config = put("target.json", node)
        source = dict(source=origin, listen=f"{LOOP}:{self.local}", audit_file="go.jsonl",
                      agents=dict(build=dict(token_file=self.token_file, nodes=[dest])),
                      nodes={dest: dict(endpoint=f"https://{self.domain}:{self.forward}",
                                        private_ip=dial_ip, ca_file="test.pem",
                                        agent_token_files={"build": service})})
        if discard_idle:
            source["nodes"][dest]["discard_idle_before_read"] = True
        self.rust_bin = str(Path(os.environ.get("CP_RUST_NODE", ROOT/"node-rs/target/debug/clusterpilot-node")).resolve())
        controller_bin = str(Path(os.environ["CP_CONTROLLER"]).resolve())
        if legacy_target:
            self.spawn("rust", [controller_bin, "node", self.node_config])
        else:
            self.spawn("rust", [self.rust_bin, self.node_config])
        self.spawn("go", [controller_bin, "controller", put("source.json", source)])
        self.legacy_target = legacy_target
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def query(self):
        req = urllib.request.Request(f"http://{LOOP}:{self.local}/v1/nodes/{self.dest}/hostname",
                                     headers={"Authorization": "Bearer " + self.agent})
        try:
            with self.opener.open(req, timeout=12) as r:
                reply = json.load(r)
        except urllib.error.HTTPError as e:
            with e:
                reply = json.load(e)
        return reply


    def task_connection(self, port):
        ctx = ssl.create_default_context(cafile=str(self.directory / "test.pem"))
        return LocalTLS(self.domain, port, context=ctx, timeout=4)

    def task(self, port, token, verb, task, expected, *, prepared=None):
        conn = prepared or self.task_connection(port)
        try:
            conn.request(verb, "/v1/lab/tasks/" + task, headers={"Authorization": "Bearer " + token})
            reply = conn.getresponse()
            body = json.load(reply)
            check(reply.status == expected, f"task {verb}: expected {expected}, got {reply.status}")
            return body
        finally:
            conn.close()

    def routes(self):
        def hop(n, other):
            return next((row["next_hop_hostname"] for row in self.ask(n, "route")
                         if row["hostname"] == other), None)
        return hop(self.origin, self.dest), hop(self.dest, self.origin)

    def path_ready(self, hop):
        costs = self.paths()
        paths_match = (costs == ("p2p", "p2p") if hop == "DIRECT" else
                       all(cost and cost.startswith("relay") for cost in costs))
        return paths_match and self.routes() == (hop, hop)

    def verify(self, phase, hop, timeout=25):
        started = time.monotonic()
        def request():
            if not self.path_ready(hop):
                return None
            reply = self.query()
            if reply.get("error") == "unreachable":
                print(phase, "retry after unreachable", reply["request_id"], flush=True)
                return None
            check("hostname" in reply, f"{phase} request failed: {reply.get('error')}")
            return reply
        try:
            reply = wait_for(phase, request, timeout)
        except TimeoutError:
            print(phase, "timed out", self.paths(), self.routes(), flush=True)
            raise
        check(self.path_ready(hop), "path changed while sampling")
        for filename in ("go.jsonl", "target.jsonl" if self.legacy_target else "rust.jsonl"):
            records = (self.directory/filename).read_text().splitlines()
            matches = [r for r in map(json.loads, records) if r["request_id"] == reply["request_id"]]
            check(len(matches) == 1 and matches[0]["sampled_at"] == reply["sampled_at"],
                  phase + " audit mismatch")
            if filename != "target.jsonl":
                check(matches[0]["source"] == self.origin and matches[0]["node"] == self.dest
                      and matches[0]["agent"] == "build",
                      phase + " audit identity mismatch")
        elapsed = time.monotonic() - started
        print(f"{phase}: {self.origin} <-> {self.dest} via {hop} in {elapsed:.2f}s {reply['request_id']}", flush=True)
        return reply

    def credential(self, n, issuer="B"):
        return self.ask(issuer, "credential", "generate", "--ttl", "600", "--credential-id",
                        "lab-" + n, "--reusable", "false")["credential_secret"]


def relay_trial(lab):
    lab.start("B")
    lab.start("C", ["B", "D"])
    lab.start("Mac", ["B", "D"])
    lab.verify("initial", "B")
    lab.start("D")
    def redundant():
        return all(any(p["ipv4"] == lab.ip["D"] and p["cost"] == "p2p"
                       for p in lab.ask(n, "peer")) for n in ("Mac", "C"))
    wait_for("second contact", redundant, 40)
    active = lab.routes()
    check(active[0] == active[1] and active[0] in ("B", "D"), f"asymmetric path {active}")
    primary = active[0]
    spare = "D" if primary == "B" else "B"
    lab.verify("before interruption", primary)
    stop(lab.procs[primary])
    lab.verify("active relay removed", spare)
    lab.start("C", ["B", "D"])
    last = lab.verify("C restarted", spare, 95)
    stop(lab.procs[spare])
    wait_for("no path", lambda: lab.paths() == (None, None), 45)
    failed = lab.query()
    check(failed.get("error") == "unreachable" and failed.get("last_success_at") == last["sampled_at"]
          and "hostname" not in failed, "invalid response during total loss")
    print("no path: unreachable", failed["request_id"], flush=True)
    lab.start(primary)
    lab.verify("relay restored", primary, 45)


def discovery_trial(lab):
    lab.start("B")
    lab.start("C", ["B"], auto=True)
    lab.start("Mac", ["B"], auto=True)
    lab.verify("automatic direct", "DIRECT", 35)
    stop(lab.procs["B"])
    lab.verify("contact removed", "DIRECT")


def issuer_trial(lab):
    lab.start("B")
    creds = {n: lab.credential(n) for n in ("Mac", "C")}
    lab.start("D", ["B"])
    spares = {n: lab.credential(n, "D") for n in ("Mac", "C")}
    for n in ("Mac", "C"):
        lab.start(n, ["B"], credential=creds[n])
    lab.verify("per-device credentials", "B")
    for n in ("Mac", "C"):
        lab.start(n, ["D"], credential=creds[n])
    lab.verify("alternate contact while B is alive", "D", 40)
    stop(lab.procs["B"])
    for n in ("Mac", "C"):
        lab.start(n, ["D"], credential=creds[n])
    try:
        lab.verify("members restarted without issuer", "D", 25)
    except TimeoutError:
        print("issuer absent: no verified route within 25s", flush=True)
    lab.start("D")
    for n in ("Mac", "C"):
        lab.start(n, ["D"], credential=creds[n])
    try:
        lab.verify("cold contact without issuer", "D", 25)
    except TimeoutError:
        print("Original IDs could not establish a verified route after D cold restart.", flush=True)
    for n in ("Mac", "C"):
        lab.start(n, ["D"], credential=spares[n])
    lab.verify("pre-authorized alternative credentials", "D", 25)


def issuer_snapshot_trial(lab):
    lab.start("B")
    peers = ("Mac", "C")
    credentials = {n: lab.credential(n) for n in peers}
    source = json.loads((lab.directory / "B-lab-credentials.json").read_text())
    allowed = ("pubkey", "groups", "allow_relay", "allowed_proxy_cidrs", "reusable",
               "expiry_unix", "created_at_unix")
    check(set(source) == {"lab-" + n for n in peers}, "unexpected credential store")
    public = {key: {field: value[field] for field in allowed} for key, value in source.items()}
    snapshot = lab.directory / "D-lab-credentials.json"

    def load_snapshot():
        snapshot.write_text(json.dumps(public))
        snapshot.chmod(0o600)

    def restart_members():
        for name in peers:
            lab.start(name, ["D"], credential=credentials[name])

    stop(lab.procs["B"])
    load_snapshot()
    lab.start("D")
    restart_members()
    last = lab.verify("cold alternate contact with only public credential entries", "D", 25)
    stop(lab.procs["C"])
    lab.ask("D", "credential", "revoke", "lab-C")
    current = json.loads(snapshot.read_text())
    check(set(current) == {"lab-Mac"} and not current["lab-Mac"].get("secret"),
          "revocation changed the wrong entry or introduced a private key")
    lab.start("D")
    restart_members()

    def arrived(name):
        return any(row["ipv4"] == lab.ip[name] and row["cost"] == "p2p"
                   for row in lab.ask("D", "peer"))

    wait_for("retained credential can still enroll", lambda: arrived("Mac"), 20)
    end = time.monotonic() + 10
    while time.monotonic() < end:
        check(not arrived("C"), "revoked credential enrolled after the alternate contact restarted")
        time.sleep(.25)
    failure = lab.query()
    check(failure.get("error") == "unreachable" and "hostname" not in failure
          and failure.get("last_success_at") == last["sampled_at"],
          "revoked device returned an unexpected service result")
    print("latest snapshot after revocation: only the retained credential enrolled;", failure["request_id"],
          flush=True)

    # Negative control for stale snapshots. Deliberately restore the earlier
    # valid file in this disposable network and record that local stock
    # EasyTier has no ClusterPilot authorization-version check.
    for n in peers + ("D",):
        stop(lab.procs[n])
    load_snapshot()
    lab.start("D")
    restart_members()
    lab.verify("old snapshot incorrectly accepts revoked credential without version enforcement", "D", 25)


def explicit_trial(lab):
    lab.start("B")
    lab.start("C", ["B"])
    lab.start("Mac", ["B", "C"])
    lab.verify("explicit direct", "DIRECT")
    lab.start("Mac", ["B"])
    lab.verify("direct unavailable", "B")
    lab.start("Mac", ["B", "C"])
    lab.verify("explicit direct restored", "DIRECT")
    stop(lab.procs["B"])
    lab.verify("contact removed", "DIRECT")


class LocalTLS(http.client.HTTPSConnection):
    def connect(self):
        raw = socket.create_connection((LOOP, self.port), timeout=self.timeout)
        try:
            self.sock = self._context.wrap_socket(raw, server_hostname=self.host)
        except BaseException:
            raw.close()
            raise


def job_trial(lab):
    job = lab.task
    lab.start("B")
    lab.start("C", ["B", "D"])
    lab.start("Mac", ["B", "D"])
    lab.verify("initial", "B")
    lab.start("D")
    lab.start("Watch", ["D"])
    def redundant():
        return all(any(p["ipv4"] == lab.ip["D"] and p["cost"] == "p2p" for p in lab.ask(n, "peer"))
                   for n in ("Mac", "C", "Watch"))
    wait_for("second contact for task", redundant, 40)
    active = lab.routes()
    check(active[0] == active[1] and active[0] in ("B", "D"), f"asymmetric path {active}")
    primary = active[0]
    spare = "D" if primary == "B" else "B"
    if primary == "D":
        lab.start("Watch", ["B"])
    lab.verify("original task path", primary)
    lab.wait_for_forward("Watch", spare, lab.domain, lab.directory / "test.pem")
    task = secrets.token_hex(16)
    received = job(lab.forward, lab.mac_service, "POST", task, 202)
    check(received["state"] == "accepted" and received["steps"] == 0, "invalid receipt")
    same = job(lab.forward, lab.mac_service, "POST", task, 200)
    check(same["accepted_unix_ms"] == received["accepted_unix_ms"], "task accepted twice")
    blocked = job(lab.watch, lab.watch_service, "POST", task, 403)
    check(blocked["error"] == "forbidden", "observer could dispatch")
    started = time.time_ns() // 1_000_000
    stop(lab.procs[primary])
    stop(lab.procs["Mac"])
    stop(lab.procs["go"])
    def result():
        receipt = job(lab.watch, lab.watch_service, "GET", task, 200)
        return receipt if receipt["state"] == "done" else None
    done = wait_for("finish after source and relay removal", result, 15)
    check(done["result"] == 91 and done["steps"] == 6
          and done["accepted_unix_ms"] == received["accepted_unix_ms"]
          and done["finished_unix_ms"] > started,
          "result was missing, replaced or completed before interruption")
    receipts = list((lab.directory/"receipts").glob("*.json"))
    check(len(receipts) == 1, "unexpected extra stored task")
    print(f"job {task}: started via {primary}; source and primary stopped; result 91 from observer via {spare}; "
          f"elapsed {done['finished_unix_ms']-received['accepted_unix_ms']}ms", flush=True)
    lab.spawn("rust", [lab.rust_bin,lab.node_config])
    def recovered():
        receipt = job(lab.target, lab.watch_service, "GET", task, 200)
        return receipt if receipt["state"] == "done" else None
    reopened = wait_for("receipt remains after target restarts", recovered, 8)
    check(reopened == done, "task changed after restarting the target application")
    print(f"job {task}: direct local inspection after target service restart verified sole receipt", flush=True)


def main():
    import argparse
    trials = {"relay": relay_trial, "direct": discovery_trial, "issuer": issuer_trial,
              "issuer-snapshot": issuer_snapshot_trial, "explicit": explicit_trial, "job": job_trial}
    parser = argparse.ArgumentParser()
    parser.add_argument("trial", choices=trials)
    args = parser.parse_args()
    with ExitStack() as stack:
        d = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        lab = Lab(stack, d)
        lab.launch_apps(task_mode=args.trial == "job")
        trials[args.trial](lab)


if __name__ == "__main__":
    main()
