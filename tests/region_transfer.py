"""Fixed M4 test on two approved, distinct Linux hosts. No production traffic.

A one-shot private systemd unit per host uses a separate network namespace.
The owner carries signed decisions and the reviewed trial file over the
existing admin channels. Only the local Rust service decides each transition.
"""
import argparse
import base64
from contextlib import ExitStack
import hashlib
import json
from pathlib import Path
import re
import secrets
import select
import shlex
import subprocess
import tempfile
import time

from easytier_lab import ROOT, check, stop
from preview_job import reference_preview

MODULES = ("easytier_lab", "preview_handoff", "preview_transfer", "region_transfer_member")


def script(role):
    # Ship only these tracked test helpers. Never send the working directory.
    here = Path(__file__).parent
    sources = {name: (here / (name + ".py")).read_text() for name in MODULES}
    return f"""
import os,sys,tempfile
from pathlib import Path
os.umask(0o077)
with tempfile.TemporaryDirectory(dir="/tmp") as base:
    for name,src in {sources!r}.items():
        (Path(base)/(name+".py")).write_text(src)
    sys.path.insert(0,base)
    from region_transfer_member import run
    run({role!r})
"""


class LocalTrial:
    def __init__(self, stack, role, alias, binary, manifest):
        self.role = role
        check(re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]+", alias), "use a registered trial host")
        name = "clusterpilot-m4-" + secrets.token_hex(8)
        cmd = ["systemd-run", "--quiet", "--collect", "--wait", "--pipe", "--unit=" + name]
        for value in ("RuntimeMaxSec=300s", "DynamicUser=yes", "PrivateTmp=yes", "PrivateNetwork=yes",
                      "PrivateDevices=yes", "ProtectSystem=strict", "ProtectHome=yes", "NoNewPrivileges=yes",
                      "MemoryMax=104M", "MemorySwapMax=0", "CPUQuota=45%"):
            cmd.extend(["-p", value])
        cmd.extend(["/usr/bin/python3", "-IBu", "-c", script(role)])
        self.proc = subprocess.Popen(
            ["ssh", "-T", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-oForwardAgent=no",
             "-oClearAllForwardings=yes", "-oIdentitiesOnly=yes", "-oControlPath=none",
             "-oConnectTimeout=15", "-oServerAliveInterval=10", "-oServerAliveCountMax=2",
             "-oLogLevel=ERROR", alias, shlex.join(cmd)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        stack.callback(self.close)
        for data in (binary, manifest):
            self.proc.stdin.write(hashlib.sha256(data).hexdigest().encode() + b" " + base64.b64encode(data) + b"\n")
        self.proc.stdin.flush()
        try:
            self.pin = self.read()["pin"]
        except Exception:
            stop(self.proc)
            raise
        print(role, name, "ready", flush=True)

    def read(self):
        check(select.select([self.proc.stdout], [], [], 45)[0], self.role + " timed out")
        data = self.proc.stdout.readline(6 * 1024 * 1024)
        check(data.endswith(b"\n"), self.role + " incomplete response")
        return json.loads(data)

    def call(self, op, **args):
        self.proc.stdin.write(json.dumps(dict(op=op, **args), separators=(",", ":")).encode() + b"\n")
        self.proc.stdin.flush()
        return self.read()

    def invoke(self, operation, **args):
        return self.call("transfer", body=dict(operation=operation, **args))

    def close(self):
        if self.proc.poll() is None:
            try:
                check(self.call("close")["stopped"] and self.proc.wait(timeout=12) == 0,
                      self.role + " cleanup")
            finally:
                stop(self.proc)
        self.proc.stdin.close()
        self.proc.stdout.close()


def run(origin, receiver, executable):
    check(origin != receiver, "separate hosts required")
    binary = executable.read_bytes()
    check(binary.startswith(b"\x7fELF") and len(binary) <= 8 * 1024 * 1024, "Linux trial build required")
    with ExitStack() as stack:
        base = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        path = base / "input.json"
        revision = subprocess.check_output(["node", "ui/build.mjs", "--prepare", path],
                                           text=True, cwd=ROOT, timeout=30).strip()
        manifest = path.read_bytes()
        check(hashlib.sha256(manifest).hexdigest() == revision, "wrong input revision")
        expected = hashlib.sha256(reference_preview(base)).hexdigest()
        c = LocalTrial(stack, "C", origin, binary, manifest)
        b = LocalTrial(stack, "B", receiver, binary, manifest)
        catalog = secrets.token_hex(32)
        for p, other in ((c, b), (b, c)):
            check(p.call("connect", peer=other.pin, catalog=catalog)["ready"], "pair not ready")
        task, next_id = secrets.token_hex(16), secrets.token_hex(16)
        plan = dict(change=secrets.token_hex(16), generation=1)
        accepted = c.call("submit", id=task)
        c.invoke("drain", **plan)
        check(c.call("frozen")["error"] == "draining", "disabled origin admitted")
        check(c.invoke("offer", deny=True, **plan)["refused"], "in-flight task exported")
        final = c.call("finish", id=task)
        check(accepted["accepted_request_id"] == final["accepted_request_id"] and
              final["sha256"] == expected and final["revision"] == revision, "different initial result")
        offer = c.invoke("offer", **plan)
        check(b.invoke("reserve", deny=True, proof=offer)["refused"], "missing copy ignored")
        copy = c.invoke("export", task=task, **plan)
        check(copy["operation"] == "stage", "not a copy")
        stage = b.call("transfer", body=copy)["statement"]
        check(stage["stage"] == "staged" and stage["receipts"] == offer["statement"]["receipts"],
              "unverified copy")
        b.invoke("reserve", proof=c.invoke("offer", **plan))
        b.call("restart")
        b.call("frozen")
        t0 = time.monotonic()
        c.invoke("retire", proof=b.invoke("refresh", **plan))
        c.call("restart")
        check(c.call("retired", id=task)["retired"], "returning origin active")
        seal = c.invoke("refresh", **plan)
        check(c.call("audit")["admissions"] == [task] and c.call("stop")["stopped"], "origin still running")
        activated = b.invoke("activate", proof=seal)
        check(activated["statement"]["stage"] == "active", "receiver inactive")
        b.call("restart")
        check(b.call("verify", id=task) == final, "result changed")
        delay = time.monotonic() - t0
        check(delay < 60, "recovery exceeded 60 seconds")
        b.call("submit", id=next_id)
        replacement = b.call("finish", id=next_id)
        seen = b.call("audit")
        check(seen["admissions"] == [next_id] and seen["downloads"] == [task] and
              replacement["sha256"] == expected, "inconsistent results")
        print("M4", plan["change"], "original", task, accepted["accepted_request_id"],
              final["accepted_ms"], final["finished_ms"], "recovered", round(delay, 3),
              "new", next_id, replacement["accepted_request_id"], "bytes", final["size"],
              "sha256", final["sha256"][:16], flush=True)
    print("both disposable workers stopped", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--origin", required=True)
    parser.add_argument("--receiver", required=True)
    parser.add_argument("--trial-binary", type=Path, required=True)
    args = parser.parse_args()
    run(args.origin, args.receiver, args.trial_binary)
