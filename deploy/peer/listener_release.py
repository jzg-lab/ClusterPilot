"""B or C only. Updated listener, unchanged device and application identities and policy floor."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import time

BASE = Path(__file__).resolve().parent
PREVIOUS = BASE.with_name("20261213-r7")


def trust(directory):
    s = directory.lstat()
    if directory.resolve(strict=True) != directory or s.st_uid or s.st_mode & 0o022:
        raise RuntimeError("review release")
    subprocess.run(["sha256sum", "--quiet", "--strict", "-c", "SHA256SUMS"], cwd=directory,
                   check=True, timeout=25, capture_output=True)


def run(role, action):
    if BASE != Path("/opt/clusterpilot-releases/20261213-r8") or os.geteuid():
        raise RuntimeError("review installation path")
    for folder in (BASE, PREVIOUS):
        trust(folder)
    sys.path.insert(0, str(PREVIOUS))
    import device_release as d

    unit = d.NODES[role][0]
    path = d.override(unit).with_name("99-clusterpilot-listener.conf")
    label = "listener-" + role.lower()
    desired = d.dropin(f"{BASE}/clusterpilot-node {d.NEXT}")

    def verify(installed):
        d.check(not path.is_symlink() and all(v.name <= path.name for v in path.parent.glob("*.conf")),
                "review service changes")
        if installed:
            d.check(d.protected(path) == desired, "different listener")
        else:
            d.check(not path.exists(), "unexpected listener")
        for old, content in d.managed(role).items():
            d.check(d.protected(old) == content, "review r7 service")
        for cfg, values in d.plan(role).items():
            d.check(d.get(cfg) == values, "review r7 settings")
        cfg = d.get(d.NEXT)
        state = json.loads(Path(cfg["audit_file"] + ".policy").read_bytes())
        d.check(state["version"] == cfg["version"] and state["node"] == role
                and (role != "C" or state.get("device_required") is True), "policy changed")
        d.active(unit, (BASE if installed else PREVIOUS) / "clusterpilot-node")
        if role == "B":
            d.active(d.PEER, PREVIOUS / "clusterpilot")
        return d.check_device(role)

    def restart(installed):
        d.cmd("systemctl", "daemon-reload")
        d.cmd("systemctl", "restart", unit)
        time.sleep(1)
        verify(installed)

    def rollback():
        if path.exists():
            d.check(d.protected(path) == desired, "unknown release")
            path.unlink()
            restart(False)
        else:
            verify(False)

    if action in ("prepare", "activate"):
        verify(False)
        d.scope(role, False)
        if action == "activate":
            d.arm(label, Path(__file__).resolve(), role)
            try:
                d.put(path, desired)
                restart(True)
            except Exception:
                rollback()
                raise
    elif action == "rollback":
        rollback()
    else:
        state = verify(True)
        if action == "confirm":
            d.disarm(label)
        print(json.dumps(state))
    print(role, action, "ok")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("role", choices=("B", "C"))
    p.add_argument("action", choices=("prepare", "activate", "verify", "confirm", "rollback"))
    args = p.parse_args()
    run(args.role, args.action)
