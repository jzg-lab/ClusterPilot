"""Provision a user-scoped contact observer alongside the existing Mac standby."""

import argparse
import os
from pathlib import Path
import plistlib
import subprocess
import sys

ROOT = Path.home() / "Library/Application Support/ClusterPilotNode"
BASE = ROOT / "links"
STANDBY = ROOT / "standby"
LABEL = "org.clusterpilot.links"
TARGET = f"gui/{os.getuid()}"
PLIST = Path.home() / ("Library/LaunchAgents/" + LABEL + ".plist")
AGENT = str(BASE / "clusterpilot-links")
CLI = str(ROOT / "easytier-cli")


def run(*args):
    return subprocess.run(args, capture_output=True, check=True, timeout=30).stdout.strip()


def main(action):
    if sys.platform != "darwin" or os.getuid() == 0 or Path(__file__).resolve().parent != BASE:
        raise RuntimeError("wrong installation")
    for path in (BASE, STANDBY):
        if path.stat().st_uid != os.getuid() or path.stat().st_mode & 0o077 or path.is_symlink():
            raise RuntimeError("check observer and inventory directory")
    os.chdir(BASE)
    os.environ["CREDENTIALS_DIRECTORY"] = str(STANDBY)
    run("shasum", "-a", "256", "-c", "SHA256SUMS")
    data = plistlib.dumps(dict(
        Label=LABEL, WorkingDirectory=str(BASE), ProgramArguments=[AGENT, "serve", CLI],
        EnvironmentVariables={"CREDENTIALS_DIRECTORY": str(STANDBY)},
        RunAtLoad=True, KeepAlive=True, ThrottleInterval=30, ProcessType="Background",
        StandardOutPath="/dev/null", StandardErrorPath="/dev/null",
    ))
    if action == "prepare":
        if os.path.lexists(PLIST):
            raise RuntimeError("observer already registered")
        run(AGENT, "init")
        with PLIST.open("xb") as f:
            os.fchmod(f.fileno(), 0o600)
            f.write(data)
    if PLIST.is_symlink() or PLIST.read_bytes() != data:
        raise RuntimeError("review installed observer")
    if action == "public":
        print(run(AGENT, "public").decode())
        return
    if action == "rollback":
        run("launchctl", "bootout", TARGET + "/" + LABEL)
        PLIST.unlink()
        return
    if action == "activate":
        run("launchctl", "bootstrap", TARGET, PLIST)
    if action in ("verify", "activate"):
        run("launchctl", "print", TARGET + "/" + LABEL)
    print(run(AGENT, "inspect", CLI).decode())


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("action", choices=["prepare", "public", "activate", "verify", "rollback"])
    try:
        main(p.parse_args().action)
    except (subprocess.SubprocessError, OSError) as exc:
        raise SystemExit("links operation failed: " + type(exc).__name__) from None
