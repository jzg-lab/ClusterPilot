"""Install one unprivileged observer on an already enrolled Linux machine.

Use a separate state directory. Never open the network management file.
The original standby and mesh units must remain unchanged, including rollback.
"""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess

BASE = Path("/opt/clusterpilot-links")
STANDBY = Path("/opt/clusterpilot-standby")
UNIT = "clusterpilot-links.service"
SERVICE = Path("/etc/systemd/system") / UNIT
HELPER = SERVICE.with_name("clusterpilot-link-local.service")
AGENT = BASE / "clusterpilot-links"
CLI = BASE / "easytier-cli"
STATE = Path("/var/lib/clusterpilot-links")


def check(cond, message):
    if not cond:
        raise RuntimeError(message)


def run(*args):
    return subprocess.run(args, capture_output=True, check=True, timeout=45).stdout.strip()


def main(role, action):
    check(BASE == Path(__file__).resolve().parent and os.geteuid() == 0, "wrong installation")
    check(BASE.stat().st_uid == 0 and not BASE.stat().st_mode & 0o022, "review permissions")
    os.chdir(BASE)
    run("sha256sum", "--strict", "-c", "SHA256SUMS")
    if action == "rollback":
        check(all(p.read_bytes() == (BASE / p.name).read_bytes() for p in (SERVICE, HELPER)), "unit changed")
        run("systemctl", "disable", "--now", UNIT)
        run("systemctl", "stop", HELPER.name)
        return
    src = STANDBY / "easytier-cli" if role == "C" else Path("/opt/clusterpilot/bin/easytier-cli")
    endpoints = STANDBY / "endpoints.json"
    check(not endpoints.is_symlink() and endpoints.stat().st_uid == 0
          and not endpoints.stat().st_mode & 0o077, "review local inventory")
    check(json.loads(endpoints.read_bytes())["role"] == role, "wrong role")
    if action == "prepare":
        check(not any(os.path.lexists(p) for p in (CLI, SERVICE, HELPER, STATE, Path("/var/lib/private/clusterpilot-links"))),
              "check existing observer")
        check(b"2.6.4" in run(src, "--version"), "review stock CLI version")
        run("systemctl", "is-active", "clusterpilot-standby.service")
        shutil.copyfile(src, CLI)
        CLI.chmod(0o755)
        run("systemd-run", "--quiet", "--pipe", "--wait", "--collect",
            "-p", "DynamicUser=yes", "-p", "User=clusterpilot-links",
            "-p", "StateDirectory=clusterpilot-links", "-p", "StateDirectoryMode=0700",
            "-p", "WorkingDirectory=/var/lib/clusterpilot-links", "-p", "UMask=0077", AGENT, "init")
        for p in (SERVICE, HELPER):
            with p.open("xb") as f:
                os.fchmod(f.fileno(), 0o644)
                f.write((BASE / p.name).read_bytes())
        run("systemctl", "daemon-reload")
    check(CLI.read_bytes() == src.read_bytes() and all(p.read_bytes() == (BASE / p.name).read_bytes()
                                                       for p in (SERVICE, HELPER)),
          "unexpected CLI or service")
    os.chdir(STATE)
    if action == "public":
        print(run(AGENT, "public").decode())
        return
    if action == "activate":
        run("systemctl", "enable", "--now", UNIT)
    if action in ("activate", "verify"):
        run("systemctl", "is-active", UNIT)
        run("systemctl", "is-active", HELPER.name)
    os.environ["CREDENTIALS_DIRECTORY"] = str(STANDBY)
    print(run(AGENT, "inspect", CLI).decode())


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("node", choices=["A", "B", "C"])
    ap.add_argument("action", choices=["prepare", "public", "activate", "verify", "rollback"])
    args = ap.parse_args()
    try:
        main(args.node, args.action)
    except (OSError, subprocess.SubprocessError, KeyError, ValueError) as exc:
        raise SystemExit("links operation failed: " + type(exc).__name__) from None
