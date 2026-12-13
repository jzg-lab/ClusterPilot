"""P7: a disposable project grant, independent of transport membership.

Only an artificial detached HEAD is readable. Running the file always uses
an isolated loopback network. No keys or routes of the real mesh are needed.
"""
from contextlib import ExitStack
import ipaddress
import json
import os
from pathlib import Path
import secrets
import socket
import ssl
import subprocess
import tempfile
import time

from retained_path import confirmed_read
from easytier_lab import LOOP, Lab, check, stop, wait_for


class Fixture:
    def __init__(self, stack, address, port, *, target="Mac"):
        check(target in ("Mac", "C"), "unknown test role")
        self.source = "Mac" if target == "C" else "C"
        self.target = target
        addr = ipaddress.IPv4Address(address)
        check(addr.is_private and not addr.is_unspecified and not addr.is_multicast and
              not addr.is_link_local and not addr.is_reserved, "private trial interface required")
        self.stack = stack
        self.binary = Path(os.environ["CP_RUST_NODE"]).resolve()
        self.base = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        self.host, self.port = str(addr), port
        self.project = "Sample" + secrets.token_hex(6)
        self.domain = "fixture.invalid"
        self.key = secrets.token_hex(32)
        self.until = int(time.time()) + 600
        self.log = self.base / "audit.jsonl"
        self.cert = self.base / "trial.pem"
        self.actor = "trial" + secrets.token_hex(6)
        self.git = self.base / "sample/.git"
        self.git.mkdir(parents=True, mode=0o700)
        (self.base / "reader").write_text(self.key)
        (self.base / "reader").chmod(0o600)
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                        "-subj", "/CN=" + self.domain, "-addext", "subjectAltName=DNS:" + self.domain,
                        "-keyout", "fixture.key", "-out", self.cert], cwd=self.base, capture_output=True,
                       check=True, timeout=12)
        self.agent = dict(source=self.source, agent=self.actor, token_file="reader", read_hostname=False,
                          read_resources=False, read_projects=[self.project],
                          require_deadline=True, expires_unix=self.until)
        self.config = dict(node=self.target, version=1, listen=f"{self.host}:{port}", projects={
            self.project: str(self.git.parent)}, callers=[self.agent], cert_file=self.cert.name,
            key_file="fixture.key", audit_file=self.log.name)
        self.proc = None
        self.seen = set()
        self.restart()

    def restart(self):
        if self.proc is not None:
            stop(self.proc)
        (self.base / "fixture.json").write_text(json.dumps(self.config))
        self.proc = subprocess.Popen([self.binary, "fixture.json"], cwd=self.base, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.stack.callback(stop, self.proc)

        def ready():
            check(self.proc.poll() is None, "detached trial target failed to start")
            if not ipaddress.IPv4Address(self.host).is_loopback:
                # Some private interfaces do not route back to the local
                # address. Check the post-bind policy, then require TLS
                # and a fresh, audited result from the other end.
                floor = self.base / "audit.jsonl.policy"
                return floor.exists() and json.loads(floor.read_bytes())["version"] == self.config["version"]
            with socket.create_connection((self.host, self.port), timeout=2) as conn:
                ctx = ssl.create_default_context(cafile=str(self.cert))
                with ctx.wrap_socket(conn, server_hostname=self.domain):
                    return True

        wait_for("temporary revision service", ready, 6)

    def revoke(self):
        self.config["version"] += 1
        self.agent["read_projects"] = []
        self.restart()

    def challenge(self):
        self.value = secrets.token_hex(20)
        tmp = self.git / "input"
        tmp.write_text(self.value + "\n")
        tmp.replace(self.git / "HEAD")

    def check(self, observation):
        body = observation["reply"]
        rid = observation["id"]
        check(rid not in self.seen and body["request_id"] == rid, "unexpected trial ID")
        self.seen.add(rid)
        rows = [r for r in map(json.loads, self.log.read_text().splitlines()) if r["request_id"] == rid]
        check(len(rows) == 1 and rows[0]["version"] == self.config["version"] and
              rows[0]["source"] == self.source and rows[0]["agent"] == self.actor and
              rows[0]["action"] == "project_revision" and rows[0]["project"] == self.project,
              "no matching trial record")
        if self.agent["read_projects"]:
            check(observation["status"] == 200 and body.get("node") == self.target and
                  rows[0]["result"] == "ok" and rows[0]["sampled_at"] == body["sampled_at"] and
                  rows[0]["revision"] == body["revision"] and body["project"] == self.project and
                  body["revision"]["commit"] == self.value, "revision or receipt mismatch")
        else:
            check(observation["status"] == 403 and rows[0]["result"] == body.get("error") == "forbidden"
                  and all("sampled_at" not in row and "revision" not in row for row in [body, rows[0]]),
                  "withdrawn project was sampled")
        print("temporary", self.source, "->", self.target, rid, observation["status"], body.get("sampled_at", "no sample"),
              observation["elapsed_ms"], "ms", flush=True)
        return rid


def run(stack, reverse=False):
    lab = Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory())))
    f = Fixture(stack, LOOP, lab.target, target="C" if reverse else "Mac")
    lab.forwards = {f.source: (lab.forward, f.target, lab.target)}
    lab.listening = {f.target: lab.target}
    lab.start("B")
    lab.start("Mac", ["B", "D"])
    lab.start("C", ["B", "D"])

    def read(via):
        lab.wait_for_forward(f.source, via, f.domain, f.cert, 35)
        f.challenge()
        from retained_reader import sample
        confirmed_read(via, lambda: lab.path_ready(via),
                       lambda: f.check(sample(LOOP, lab.forward, f.project, f.key, f.cert.read_text())),
                       time.monotonic() + 20, spacing=0.25)

    read("B")
    stop(lab.procs["B"])
    lab.start("D")
    read("D")
    lab.start("C", ["D"])
    read("D")
    f.revoke()
    read("D")
    f.restart()
    read("D")


if __name__ == "__main__":
    for reverse in (False, True):
        with ExitStack() as stack:
            run(stack, reverse)
