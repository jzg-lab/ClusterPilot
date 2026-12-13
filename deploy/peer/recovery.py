"""Update only A's controller or B's local caller from r5 to r6. Never restart the mesh, login, UI or target."""

import argparse
from contextlib import closing
import os
from pathlib import Path
import sqlite3
import subprocess
import time

from release import BASE, arm, check, cmd, disarm, dropin, override, put

R4 = BASE.with_name("20261213-r4")
R5 = BASE.with_name("20261213-r5")
FIRST = BASE.with_name("20261213-r1")
TURNS = "file:/var/lib/clusterpilot-agent/web-chat.sqlite3?mode=ro"


def current(unit):
    pid = int(subprocess.check_output(["systemctl", "show", unit, "-p", "MainPID", "--value"], timeout=5))
    check(pid > 1, "inactive caller")
    return Path(f"/proc/{pid}/exe").resolve(strict=True)


def run(role, action):
    check(BASE == Path("/opt/clusterpilot-releases/20261213-r6") and os.getuid() == 0, "unexpected release")
    unit = "clusterpilot-controller" if role == "A" else "clusterpilot-peer"
    file = R4 / "settings.json" if role == "A" else FIRST / "source.json"
    path = override(unit).with_name("96-clusterpilot-transport.conf")
    previous = path.with_name("95-clusterpilot-recovery.conf")
    prior = path.with_name("90-clusterpilot-continuity.conf")
    old = dropin(f"{R4}/clusterpilot controller {file}")
    if role == "A":
        old += b"LoadCredential=read-window:/etc/clusterpilot/read-window.seed\n"
    new = dropin(f"{BASE}/clusterpilot controller {file}")
    label = "transport-" + role.lower()
    for directory in (BASE, R5, R4):
        check(
            directory.resolve() == directory
            and directory.stat().st_uid == 0
            and not directory.stat().st_mode & 0o022,
            "unexpected release permissions",
        )
        subprocess.run(["sha256sum", "--quiet", "-c", "SHA256SUMS"], cwd=directory, timeout=30, check=True)
    check(
        not any(p.is_symlink() for p in (path, previous, prior))
        and prior.read_bytes() == old
        and previous.read_bytes() == dropin(f"{R5}/clusterpilot controller {file}"),
        "review configuration",
    )
    check(all(f.name <= path.name for f in path.parent.glob("*.conf")), "newer service override")

    def active(folder):
        check(current(unit) == folder / "clusterpilot", "unexpected running caller")
        cmd("systemctl", "is-active", unit)

    def restart(folder):
        cmd("systemctl", "daemon-reload")
        cmd("systemctl", "restart", unit)
        time.sleep(1)
        active(folder)

    def rollback():
        if path.exists():
            check(path.read_bytes() == new, "different caller override")
            path.unlink()
            restart(R5)
        else:
            active(R5)

    if action in ("prepare", "activate"):
        check(not path.exists(), "upgrade already installed")
        active(R5)
        if role == "A":
            with closing(sqlite3.connect(TURNS, uri=True)) as db:
                check(
                    not db.execute("SELECT 1 FROM turns WHERE state='working' LIMIT 1").fetchone(),
                    "Pi working",
                )
        if action == "activate":
            arm(label, Path(__file__).resolve(), role)
            try:
                put(path, new)
                restart(BASE)
            except Exception:
                rollback()
                raise
    elif action == "rollback":
        rollback()
    else:
        check(path.read_bytes() == new, "missing update")
        active(BASE)
        if action == "confirm":
            disarm(label)
    print(role, action, "ok")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("role", choices=("A", "B"))
    p.add_argument("action", choices=("prepare", "activate", "verify", "confirm", "rollback"))
    args = p.parse_args()
    run(args.role, args.action)
