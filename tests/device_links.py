"""Exercise signed device routes with two independent live connections, all on loopback.

Uses only throwaway roots and device keys. No EasyTier instance or SSH required.
Also provides helpers for the opt-in isolated regional test.
"""
from contextlib import ExitStack
from pathlib import Path
import json
import os
import secrets
import socket
import subprocess
import tempfile
import time

from easytier_lab import Lab, LOOP, check, wait_for, stop


def route(who="Mac"):
    return dict(source=who, target="C", service="node-read-v1")


def profile(client, listen, upstream, who="Mac"):
    return dict(client=client, listen=listen, upstream=upstream, route=route(who))


class Devices:
    def __init__(self, lab, names=("Mac", "C", "Peer")):
        self.lab = lab
        self.root = lab.directory
        self.bin = str(Path(os.environ["CP_DEVICE"]).resolve())
        self.keys = {}
        self.call("authority", "issuer", lab.network)
        self.public = self.root / "issuer" / "public.key"
        for name in names:
            self.enroll(name)

    def enroll(self, who, alias=None):
        folder = alias or who
        self.call("enroll", folder, self.lab.network, who, self.public)
        self.keys[folder] = (self.root / folder / "public.key").read_text()

    def call(self, *args, reject=False):
        result = subprocess.run([self.bin, *args], cwd=self.root, capture_output=True, timeout=6)
        if reject:
            check(result.returncode == 1, "unexpected acceptance")
            return
        check(result.returncode == 0, "device action failed " + args[0])
        return json.loads(result.stdout)

    def issue(self, version, members, sources, *, ttl=420, overrides=None, reject=False):
        now = int(time.time()) - 1
        devices = [dict(id=k, public=self.keys[(overrides or {}).get(k, k)], expires_unix=now + ttl)
                   for k in members]
        data = dict(network=self.lab.network, version=version, issued_unix=now, expires_unix=now + ttl,
                    devices=devices, routes=[route(k) for k in sources])
        req = self.root / "policy.json"
        req.write_text(json.dumps(data))
        published = self.call("sign", "issuer", req, reject=reject)
        if reject:
            return
        check(published["version"] == version, "wrong publication")
        p = self.root / f"{version}.signed"
        p.write_bytes((self.root / "issuer/current.signed").read_bytes())
        return p

    def apply(self, who, record, reject=False):
        return self.call("apply", who, record, reject=reject)

    def no_signer(self):
        (self.root / "issuer/private.pk8").unlink()

    def serve(self, node, cfg, tag=None):
        key = tag or "device-" + node
        path = self.root / (key + ".json")
        path.write_text(json.dumps(cfg))
        self.lab.spawn(key, [self.bin, "serve", node, str(path)])
        return self.lab.procs[key]


def endpoint(port):
    return socket.create_connection((LOOP, port), timeout=3)


def closed(s):
    try:
        # A timeout is not proof of revocation.
        check(s.recv(1) == b"", "unexpected payload after removal")
    except (ConnectionResetError, BrokenPipeError):
        pass


def data(flow):
    for tx, rx in [flow, flow[::-1]]:
        payload = secrets.token_bytes(12)
        tx.sendall(payload)
        received = bytearray()
        while len(received) < len(payload):
            packet = rx.recv(12 - len(received))
            check(packet, "unexpected disconnect")
            received.extend(packet)
        check(received == payload, "traffic mismatch")


def trial(lab):
    devices = Devices(lab)
    all_ids = ["Mac", "C", "Peer"]
    both = ["Mac", "Peer"]
    v1 = devices.issue(1, all_ids, both)
    for name in all_ids:
        devices.apply(name, v1)
    devices.call("sign", "Mac", "policy.json", reject=True)
    devices.enroll("Mac", "unlisted")
    devices.apply("unlisted", v1)
    v2 = devices.issue(2, ["C", "Peer"], ["Peer"])
    devices.issue(3, all_ids, both, reject=True)
    v3 = devices.issue(3, all_ids, both, overrides={"Mac": "unlisted"})
    # Renewal of a route which did not change must not force a reconnect.
    v4 = devices.issue(4, all_ids, both, overrides={"Mac": "unlisted"}, ttl=18)
    devices.no_signer()
    bridge = {}
    clients = {}
    target = lab.stack.enter_context(socket.socket())
    target.bind((LOOP, 0))
    target.listen()
    target.settimeout(4)
    app = target.getsockname()[1]

    def server(name):
        devices.serve("C", profile(False, bridge[name], app, name), "incoming-" + name)

        def ready():
            with endpoint(bridge[name]):
                return True
        wait_for("device listening", ready, 4)

    def client(name, folder):
        port = clients[name]
        devices.serve(folder, profile(True, port, bridge[name], name), "outgoing-" + name)

    def connect(name):
        s = wait_for("caller listening", lambda: endpoint(clients[name]), 5)
        lab.stack.enter_context(s)
        s.sendall(b"x")
        t, _ = target.accept()
        lab.stack.enter_context(t)
        t.settimeout(3)
        check(t.recv(1) == b"x", "unauthenticated connection")
        data((s, t))
        return s, t

    def denied(name):
        with wait_for("caller startup", lambda: endpoint(clients[name]), 5) as s:
            try:
                s.sendall(b"x")
                closed(s)
            except (ConnectionResetError, BrokenPipeError):
                pass

    for name in both:
        bridge[name] = lab.port()
        clients[name] = lab.port()
        server(name)
        client(name, "unlisted" if name == "Mac" else name)
    denied("Mac")
    client("Mac", "Mac")
    old, surviving = connect("Mac"), connect("Peer")
    start = time.monotonic()
    devices.apply("C", v2)
    closed(old[1])
    closed(old[0])
    elapsed = time.monotonic() - start
    check(elapsed < 3, "withdrawal exceeded local bound")
    data(surviving)
    denied("Mac")
    devices.apply("C", v1, reject=True)
    stop(lab.procs["incoming-Mac"])
    server("Mac")
    denied("Mac")
    data(surviving)
    devices.apply("C", v3)
    devices.apply("unlisted", v3)
    time.sleep(.45)
    denied("Mac")
    client("Mac", "unlisted")
    replacement = connect("Mac")
    data(surviving)
    print("withdrawal ms", round(elapsed * 1000), "replay denied, old peer refused, other connection survived",
          flush=True)
    for name in ["C", "unlisted", "Peer"]:
        devices.apply(name, v4)
    data(surviving)
    data(replacement)
    expires = json.loads(v4.read_text())["body"]["roster"]["expires_unix"]
    check(0 < expires - time.time() <= 18, "invalid deadline")
    for s, t in (replacement, surviving):
        t.settimeout(max(3, expires - time.time() + 3))
        closed(t)
        closed(s)
    check(int(time.time()) >= expires, "premature disconnection")
    devices.call("check", "C", reject=True)
    server("Mac")
    denied("Mac")
    print("real expiry and cold restart denied", flush=True)


if __name__ == "__main__":
    with ExitStack() as stack:
        trial(Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory()))))
