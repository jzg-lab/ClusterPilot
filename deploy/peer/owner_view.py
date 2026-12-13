"""Publish bounded owner history on A and switch the UI without touching either controller.

Run next to release.py, peer_report.py and the compiled ui/ in a fresh release.
The previous 60- drop-in stays in place. The UI user never gets ledger access.
"""
import argparse
from contextlib import closing
import json
import os
from pathlib import Path
import pwd
import sqlite3
import time

from release import BASE, arm, check, cmd, disarm, dropin, override, put
from peer_report import reconcile
from ui.peer_history import load_history, project, HISTORY

UNIT = "clusterpilot-ui"
SWITCH = override(UNIT).with_name("70-clusterpilot-owner.conf")
NEW = dropin(f"/usr/bin/python3 -B {BASE}/ui/server.py")
LEDGER = "file:/var/lib/clusterpilot-receipts/BC.sqlite3?mode=ro"
TURNS = "file:/var/lib/clusterpilot-agent/web-chat.sqlite3?mode=ro"
TIMER = "owner-view"


def publish():
    with closing(sqlite3.connect(LEDGER, uri=True)) as db:
        rows = db.execute("SELECT event FROM receipts WHERE source='B' AND target='C' ORDER BY event")
        history = project(reconcile("B", "C", (json.loads(s) for s, in rows)))
    put(HISTORY, json.dumps(history).encode(), 0o640, pwd.getpwnam("cp-agent").pw_gid)
    check(load_history([{"id":"B"},{"id":"C"}]) == (history if history["rows"] else None), "invalid export")
    print("owner history rows", len(history["rows"]))


def restart():
    cmd("systemctl", "daemon-reload")
    cmd("systemctl", "restart", UNIT)
    time.sleep(1)
    cmd("systemctl", "is-active", UNIT)


def rollback():
    if SWITCH.exists():
        check(SWITCH.read_bytes() == NEW, "different UI release active")
        SWITCH.unlink()
    restart()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=("publish", "activate", "confirm", "rollback"))
    action = parser.parse_args().action
    check(os.geteuid() == 0 and BASE.stat().st_uid == 0 and not BASE.stat().st_mode & 0o022,
          "root-owned release required")
    check(override(UNIT).is_file(), "missing previous UI")
    if action == "publish":
        publish()
    elif action == "activate":
        check(not SWITCH.exists(), "UI already active")
        for name in ("index.html", "style.css", "static/scene.js", "static/app.js", "server.py",
                     "pi_chat.py", "pi_config.py", "peer_history.py"):
            path = BASE/"ui"/name
            check(path.is_file() and not path.is_symlink() and path.stat().st_uid == 0, "incomplete or untrusted UI")
        cmd("systemctl", "is-active", UNIT, "clusterpilot-controller")
        publish()
        with closing(sqlite3.connect(TURNS, uri=True)) as db:
            check(not db.execute("SELECT 1 FROM turns WHERE state='working' LIMIT 1").fetchone(),
                  "wait for current Pi conversation")
        arm(TIMER, Path(__file__).resolve())
        try:
            put(SWITCH, NEW)
            restart()
        except Exception:
            rollback()
            raise
    elif action == "confirm":
        check(SWITCH.read_bytes() == NEW, "different UI release active")
        cmd("systemctl", "is-active", UNIT, "clusterpilot-controller")
        disarm(TIMER)
    else:
        rollback()


if __name__ == "__main__":
    main()
