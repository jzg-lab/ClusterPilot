"""Install an owner-approved publication job under the signed-in macOS user.

The separate 'public' command emits the enrollment code. The 'import' command
accepts a single sealed assignment from the authenticated management channel.
Neither command handles a website login or grants business permissions.
"""
import argparse
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import time

ROOT = Path.home() / "Library/Application Support/ClusterPilotNode"
BASE = ROOT / "publisher"
LABEL = "org.clusterpilot.publisher"
TARGET = "gui/" + str(os.getuid())
PLIST = Path.home() / ("Library/LaunchAgents/" + LABEL + ".plist")
AGENT = BASE / "clusterpilot-publisher"


def run(*args, payload=b""):
    return subprocess.run(args, input=payload, capture_output=True, check=True,
                          timeout=25, cwd=BASE).stdout.strip()


def main(action):
    if sys.platform != "darwin" or os.getuid() == 0 or Path(__file__).resolve().parent != BASE:
        raise RuntimeError("unexpected installation")
    os.umask(0o077)
    if BASE.resolve() != BASE or BASE.stat().st_uid != os.getuid() or BASE.stat().st_mode & 0o077:
        raise RuntimeError("review publisher installation")
    run("shasum", "-a", "256", "-c", "SHA256SUMS")
    run("codesign", "--verify", "--strict", AGENT)
    data = plistlib.dumps(dict(
        Label=LABEL, WorkingDirectory=str(BASE), ProgramArguments=[str(AGENT), "serve"],
        RunAtLoad=True, KeepAlive=True, ThrottleInterval=20, ProcessType="Background",
        AbandonProcessGroup=False, ExitTimeOut=12, StandardOutPath="/dev/null", StandardErrorPath="/dev/null",
    ))
    if action == "prepare":
        if os.path.lexists(PLIST) or os.path.lexists(BASE / "decision.json"):
            raise RuntimeError("publisher already installed")
        run(AGENT, "self-test")
        run(AGENT, "init")
        with PLIST.open("xb") as out:
            os.fchmod(out.fileno(), 0o600)
            out.write(data)
            out.flush()
            os.fsync(out.fileno())
        print("publisher prepared, not activated")
        return
    if PLIST.is_symlink() or PLIST.read_bytes() != data or PLIST.stat().st_uid != os.getuid():
        raise RuntimeError("review installed publisher")
    if action == "public":
        print(run(AGENT, "public").decode())
        return
    if action == "import":
        run(AGENT, "import", payload=sys.stdin.buffer.read(2049))
        print("publisher assignment accepted")
        return
    if action == "rollback":
        run("launchctl", "bootout", TARGET + "/" + LABEL)
        print("publisher unloaded, keychain and decision retained")
        return
    if action == "activate":
        run("launchctl", "bootstrap", TARGET, PLIST)
    run("launchctl", "print", TARGET + "/" + LABEL)
    for _ in range(35):
        try:
            status = run(AGENT, "inspect").decode()
            if action == "verify" or "state running" in status or "state stopped" in status:
                print(status)
                return
        except subprocess.CalledProcessError:
            pass
        time.sleep(1)
    raise RuntimeError("publisher has not confirmed startup")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("action", choices=["prepare", "public", "import", "activate", "verify", "rollback"])
    try:
        main(p.parse_args().action)
    except (OSError, subprocess.SubprocessError, RuntimeError) as exc:
        raise SystemExit("publisher operation failed: " + type(exc).__name__) from None
