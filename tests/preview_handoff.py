"""Two local Rust providers. No changes to the online network, live grants or permanent storage."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from pathlib import Path
import hashlib
import json
import os
import secrets
import socket
import ssl
import subprocess
import tempfile
import threading
import time

from easytier_lab import LOOP, LocalTLS, ROOT, check, stop, wait_for


def port():
    with socket.socket() as sock:
        sock.bind((LOOP, 0))
        return sock.getsockname()[1]


class Provider:
    def __init__(self, stack, parent, name, revision):
        self.binary = str(Path(os.environ["CP_RUST_NODE"]).resolve())
        self.name = name
        self.revision = revision
        self.host = "trial-" + name.lower() + ".invalid"
        self.path = parent / name
        self.path.mkdir(mode=0o700)
        self.port = port()
        self.spool = self.path / "out"
        self.hold = self.spool / ".test-hold"
        self.drain = self.spool / ".drain"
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
                "/CN=" + self.host,
                "-addext",
                "subjectAltName=DNS:" + self.host,
                "-keyout",
                "test.key",
                "-out",
                "test.pem",
            ],
            cwd=self.path,
            capture_output=True,
            check=True,
        )
        self.tls = ssl.create_default_context(cafile=str(self.path / "test.pem"))
        self.tokens = {}
        self.cfg = dict(
            listen=f"{LOOP}:{self.port}",
            node=name,
            version=1,
            audit_file="events.jsonl",
            cert_file="test.pem",
            key_file="test.key",
            callers=[],
            preview=dict(manifest_file="../input.json", sha256=revision, spool="out"),
        )
        for who in ("Mac", "Other", "Watch"):
            self.tokens[who] = secrets.token_hex(32)
            (self.path / who).write_text(self.tokens[who])
            self.cfg["callers"].append(
                dict(
                    source=who,
                    token_file=who,
                    agent="project",
                    preview_submit=who != "Watch",
                    preview_read=who == "Watch",
                )
            )
        self.start(stack)

    def start(self, stack):
        (self.path / "node.json").write_text(json.dumps(self.cfg))
        self.proc = subprocess.Popen([self.binary, "node.json"], cwd=self.path, stdin=subprocess.DEVNULL)
        stack.callback(stop, self.proc)

        def ready():
            check(self.proc.poll() is None, "provider failed")
            # The listener is bound before the policy and private spool open.
            # Wait for TLS so an immediate stop cannot race initialization.
            client = LocalTLS(self.host, self.port, context=self.tls, timeout=2)
            try:
                client.connect()
                return self.spool.is_dir()
            finally:
                client.close()

        wait_for("ready", ready, 8)

    def call(self, who, task, expected, get=False, download=False, deadline="auto"):
        req = secrets.token_hex(16)
        if deadline == "auto":
            deadline = int(time.time()*1000)+60_000
        url = "/v1/preview/" + task + ("/artifact" if download else "")
        conn = LocalTLS(self.host, self.port, context=self.tls, timeout=5)
        try:
            conn.request(
                "GET" if get or download else "POST",
                url,
                headers={
                    "Authorization": "Bearer " + self.tokens[who],
                    "X-Preview-Revision": self.revision,
                    **({"X-ClusterPilot-Deadline-Ms": str(deadline)} if deadline is not None else {}),
                    "X-Request-ID": req,
                },
            )
            response = conn.getresponse()
            data = response.read()
            check(
                response.status in expected and response.getheader("X-Request-ID") == req,
                f"unexpected status {response.status} for {self.name}",
            )
            if download:
                return data
            value = json.loads(data)
            check(value["request_id"] == req, "bad correlation")
            return value.get("receipt", value)
        finally:
            conn.close()

    def completed(self, task):
        def read():
            value = self.call("Watch", task, [200], get=True)
            return value if value["state"] == "done" else None

        return wait_for("completion", read, 8)

    def inspect(self, backup, expected=None, deny=False):
        cmd = (
            ["preview-report", self.spool, backup]
            if expected is None
            else ["preview-verify", self.spool, backup, expected]
        )
        p = subprocess.run([self.binary, *cmd], cwd=self.path, capture_output=True, timeout=4)
        check((p.returncode != 0) == deny, f"unexpected file verification: {p.returncode}")
        if p.stdout:
            return json.loads(p.stdout)


def run(directory, stack):
    revision = subprocess.check_output(
        ["node", "ui/build.mjs", "--prepare", directory / "input.json"], text=True, cwd=ROOT
    ).strip()
    c = Provider(stack, directory, "C", revision)
    d = Provider(stack, directory, "D", revision)
    archive = directory / "archive"
    archive.mkdir(mode=0o700)
    original = secrets.token_hex(16)
    c.hold.touch()
    first = c.call("Mac", original, [202])
    c.drain.touch()
    check(c.call("Other", secrets.token_hex(16), [503])["error"] == "draining", "source still admits")
    check(
        c.call("Mac", original, [200])["accepted_request_id"] == first["accepted_request_id"],
        "duplicate admission",
    )
    # Two authorized clients saw one free slot on D. Only one can acquire it.
    d.hold.touch()
    barrier = threading.Barrier(2)

    def compete(who):
        task = secrets.token_hex(16)
        barrier.wait(timeout=5)
        return task, d.call(who, task, [202, 429])

    with ThreadPoolExecutor(max_workers=2) as pool:
        contenders = list(pool.map(compete, ("Mac", "Other")))
    winners = [task for task, value in contenders if value.get("state") == "accepted"]
    check(
        len(winners) == 1 and sum(value.get("error") == "busy" for _, value in contenders) == 1,
        "double allocation",
    )
    d.hold.unlink()
    replacement = d.completed(winners[0])
    c.hold.unlink()
    receipt = c.completed(original)
    print(
        "drained",
        original,
        receipt["accepted_request_id"],
        "alternate",
        winners[0],
        replacement["accepted_request_id"],
        "other request busy",
        flush=True,
    )
    no_copy = c.inspect(archive)
    check(no_copy["draining"] and no_copy["blocked_tasks"] == 1, "unique copy not blocked")
    data = c.call("Watch", original, [200], download=True)
    check(hashlib.sha256(data).hexdigest() == receipt["sha256"] == replacement["sha256"], "different outputs")
    # Closing the network service cannot silently authorize removal without an archive.
    stop(c.proc)
    c.inspect(archive, no_copy["version"], deny=True)
    c.start(stack)
    c.drain.unlink()
    check(c.call("Watch", original, [200], download=True) == data, "cancel lost an original")
    rid = archive / (original + ".json")
    html = archive / (original + ".html")
    rid.write_text(json.dumps(receipt))
    html.write_bytes(data)
    before = c.inspect(archive)
    check(not before["draining"] and before["blocked_tasks"] == 0 and not before["verified"], "bad preflight")
    c.drain.touch()
    final = c.inspect(archive)
    c.inspect(archive, final["version"], deny=True)  # process still accepts reads and holds its lock
    stop(c.proc)
    c.inspect(archive, before["version"], deny=True)
    c.inspect(archive, no_copy["version"], deny=True)
    html.write_bytes(b"partial")
    c.inspect(archive, final["version"], deny=True)
    html.unlink()
    html.symlink_to(c.spool / (original + ".html"))
    c.inspect(archive, final["version"], deny=True)
    html.unlink()
    html.write_bytes(data)
    verified = c.inspect(archive, final["version"])
    check(verified["verified"] and verified["scope"] == "preview_files_only", "bad proof")
    check(verified["valid_until_ms"] - verified["observed_at_ms"] == 30_000, "file review duration")
    c.drain.unlink()
    c.drain.touch()
    c.inspect(archive, final["version"], deny=True)
    current = c.inspect(archive)
    check(c.inspect(archive, current["version"])["verified"], "new review not accepted")
    check(d.call("Watch", winners[0], [200], download=True) == data, "unrelated output affected")
    check(len(list(c.spool.glob("*.json"))) == len(list(d.spool.glob("*.json"))) == 1, "extra tasks")
    print(
        "single copy, active lock, stale report, cancellation, corrupt and linked copies passed; files verified",
        verified["version"],
        "same filesystem",
        verified["same_filesystem"],
        flush=True,
    )
    # A returning copy with an old service configuration must fail after a new local floor was accepted.
    original_cfg = (c.path / "node.json").read_bytes()
    c.cfg["version"] = 2
    c.cfg["callers"][0]["preview_submit"] = False
    c.start(stack)
    check(c.call("Mac", original, [403])["error"] == "forbidden", "withdrawal not enforced")
    stop(c.proc)
    (c.path / "old.json").write_bytes(original_cfg)
    result = subprocess.run([c.binary, "old.json"], cwd=c.path, capture_output=True, timeout=4)
    check(result.returncode != 0, "old provider identity was accepted")
    print("new policy denied old submitter, stale config restart blocked", flush=True)


if __name__ == "__main__":
    with ExitStack() as stack:
        run(Path(stack.enter_context(tempfile.TemporaryDirectory())), stack)
