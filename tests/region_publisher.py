"""Temporary A-side publisher for region_shared. Only synthetic material on stdin."""
from pathlib import Path
import ipaddress
import json
import os
import select
import shlex
import subprocess
import time
from easytier_lab import check, stop

REMOTE = r"""
import json, os, subprocess, sys, tempfile, time
from pathlib import Path
from contextlib import suppress
from base64 import b64decode
base = Path("/opt/clusterpilot-admission")
os.umask(0o077)
with tempfile.TemporaryDirectory() as work:
    d = Path(work)
    inputs = json.loads(sys.stdin.readline())
    cfg = inputs["config"]
    assert cfg["network"].startswith("cp-lab-") and cfg["ip"].startswith("10.245.77.")
    (d / "publisher.json").write_text(json.dumps(cfg))
    (d / "public.key").write_text(inputs["public"])
    (d / "current.signed").write_text(inputs["signed"])
    def launch():
        env = dict(PATH="/usr/bin:/bin", LANG="C", CREDENTIALS_DIRECTORY=work,
                   ET_NETWORK_NAME=cfg["network"], ET_NETWORK_SECRET=inputs["secret"],
                   ET_LOCAL_PRIVATE_KEY=inputs["local"])
        return subprocess.Popen(["/usr/bin/python3","-IB",str(base / "admission_guard.py"),
            str(d / "publisher.json"), str(d / "contact"), work, "--provisioned"],
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
    def ready():
        for _ in range(50):
            marker = d / "state.json"
            if proc.poll() is not None:
                break
            if marker.exists():
                status=json.loads(marker.read_text())
                if status["version"] == 1 and status["active_members"] == 2:
                    print("guarded",flush=True)
                    return
            time.sleep(.2)
        raise SystemExit(2)
    def finish():
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=5)
    proc=launch()
    try:
        ready()
        for line in sys.stdin:
            if line.strip()!="restart":
                break
            finish()
            proc=launch()
            ready()
    finally:
        finish()
    print("clean",flush=True)
"""


def manager():
    folder = Path.home() / ".clusterpilot-ui"
    target = (folder / "target").read_text().strip()
    origin = str(ipaddress.IPv4Address(target.split("@")[-1]))
    check(ipaddress.IPv4Address(origin).is_global, "expected configured public A")
    return origin, ["ssh", "-T", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-oIdentitiesOnly=yes",
                    "-oClearAllForwardings=yes", "-oForwardAgent=no", "-oControlPath=none", "-oConnectTimeout=12",
                    "-oLogLevel=ERROR", "-i", (folder / "identity").read_text().strip(), target]


class Outbound:
    def __init__(self, lab, standby, port, public, record):
        origin, ssh = manager()
        check(origin != standby and lab.network.startswith("cp-lab-"), "isolated test only")
        cfg = dict(core="/opt/clusterpilot/bin/easytier-core", verifier="/opt/clusterpilot-admission/clusterpilot-membership",
                   network=lab.network, ip=lab.ip["E"], rpc=lab.rpc["E"], relay=standby, port=port)
        settings = dict(config=cfg, public=public.read_text(), signed=record.read_text(), secret=lab.secret,
                        local=lab.keys["E"])
        command = ["systemd-run", "--quiet", "--collect", "--wait", "--pipe", "--unit=" + lab.network + "-guard",
                   "-p", "RuntimeMaxSec=540s", "-p", "DynamicUser=yes", "-p", "PrivateDevices=yes",
                   "-p", "PrivateTmp=yes", "-p", "ProtectHome=yes", "-p", "ProtectSystem=strict",
                   "-p", "NoNewPrivileges=yes", "-p", "MemoryMax=128M", "-p", "TasksMax=64",
                   "-p", "CPUQuota=30%", "-p", "IPAddressDeny=any", "-p", "IPAddressAllow=" + standby + "/32",
                   "-p", "InaccessiblePaths=-/etc/clusterpilot -/etc/ssh -/var/lib/clusterpilot-easytier",
                   "/usr/bin/python3", "-IBu", "-c", REMOTE]
        self.proc = subprocess.Popen([*ssh, shlex.join(command)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.DEVNULL, text=True)
        lab.stack.callback(self.close)
        self.send(json.dumps(settings), "guarded")

    def send(self, payload, expected):
        self.proc.stdin.write(payload + "\n")
        self.proc.stdin.flush()
        check(select.select([self.proc.stdout], [], [], 35)[0] and self.proc.stdout.readline().strip() == expected,
              "check temporary remote publisher")
        print("A separate publisher", expected, flush=True)

    def close(self):
        if self.proc.poll() is None:
            try:
                self.send("exit", "clean")
                self.proc.wait(timeout=5)
            finally:
                stop(self.proc)
