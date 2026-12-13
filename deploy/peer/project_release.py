"""Increment A from r1/r2/web2. Never replace owner state or enroll a device."""
import argparse
from contextlib import closing
import json
import os
from pathlib import Path
import pwd
import sqlite3
import subprocess
import time

from owner_view import TURNS, publish
from release import BASE, SYSTEM, arm, check, cmd, disarm, dropin, override, pi_paths, put, switch_pi

OLD = BASE.with_name("20261213-r1")
OLD_UI = BASE.with_name("20261213-r2")
OLD_WEB = BASE.with_name("20261213-web2")
WEB = BASE.with_name("20261213-web3")
LINK = Path("/opt/clusterpilot-web")
TIMER = "project-reader"
CONTROLLER = "clusterpilot-controller"
UI = "clusterpilot-ui"
GATEWAY = "clusterpilot-web"
UNITS = (CONTROLLER, UI, GATEWAY)
SWITCHES = {
    override(CONTROLLER).with_name("80-clusterpilot-project.conf"):
        dropin(f"{BASE}/clusterpilot controller {BASE}/settings.json"),
    override(UI).with_name("80-clusterpilot-project.conf"):
        dropin(f"/usr/bin/python3 -B {BASE}/ui/server.py"),
}


def no_chat():
    with closing(sqlite3.connect(TURNS, uri=True)) as db:
        check(not db.execute("SELECT 1 FROM turns WHERE state='working' LIMIT 1").fetchone(),
              "wait for current Pi conversation")


def settings():
    cfg = json.loads((OLD / "settings.json").read_text())
    agent = cfg["agents"]["management"]
    check("Mac" in cfg["nodes"] and "Mac" in agent["nodes"] and not agent.get("project_nodes")
          and cfg.get("source", "A") == "A", "review existing project grants")
    agent["project_nodes"] = {"ClusterPilot": ["Mac"]}
    return json.dumps(cfg).encode()


def check_release():
    check(BASE == Path("/opt/clusterpilot-releases/20261213-r3"), "unexpected release")
    for directory in (BASE, OLD, OLD_UI, OLD_WEB, WEB):
        check(directory.resolve() == directory and directory.stat().st_uid == 0
              and not directory.stat().st_mode & 0o022, "untrusted release")
        subprocess.run(["sha256sum", "--quiet", "-c", "SHA256SUMS"], check=True, cwd=directory)
    for version in (WEB, OLD_WEB):
        check((version / "clusterpilot-web.service").read_bytes() ==
              (SYSTEM / (GATEWAY + ".service")).read_bytes(), "unexpected service definition")
    check(override(CONTROLLER).read_bytes() == dropin(f"{OLD}/clusterpilot controller {OLD}/settings.json")
          and override(UI).with_name("70-clusterpilot-owner.conf").read_bytes() ==
          dropin(f"/usr/bin/python3 -B {OLD_UI}/ui/server.py"), "review previous release")
    check(LINK.is_symlink() and LINK.resolve() == OLD_WEB and not any(p.exists() for p in SWITCHES),
          "different release active")
    for active, name in pi_paths():
        check(active.stat().st_uid == 0 and not active.is_symlink() and
              active.read_bytes() == (OLD / name).read_bytes(), "different Pi tool version active")
    for unit in UNITS:
        cmd("systemctl", "is-active", unit)


def stage():
    check_release()
    saved = BASE / "previous"
    saved.mkdir(mode=0o700)
    for active, name in pi_paths():
        put(saved / name, active.read_bytes(), 0o600)
    wrapper = (saved / "clusterpilot-agent").read_bytes()
    marker = b"clusterpilot_candidates"
    check(wrapper.count(marker) == 1 and b"clusterpilot_projects" not in wrapper,
          "unexpected Pi tools")
    put(BASE / "clusterpilot-agent", wrapper.replace(marker, marker + b",clusterpilot_projects,clusterpilot_revision"), 0o700)
    put(BASE / "settings.json", settings(), 0o640, pwd.getpwnam("cp-controller").pw_gid)
    publish()


def change_site(target):
    check(LINK.is_symlink() and LINK.resolve() in (OLD_WEB, WEB), "unrecognized site")
    if LINK.resolve() != target:
        temp = LINK.with_name(".clusterpilot-web3-" + str(os.getpid()))
        temp.symlink_to(target)
        os.replace(temp, LINK)
        cmd("systemctl", "restart", GATEWAY)


def restart():
    cmd("systemctl", "daemon-reload")
    cmd("systemctl", "restart", CONTROLLER, UI)


def verify():
    time.sleep(1)
    for unit in UNITS:
        cmd("systemctl", "is-active", unit)
    check((Path("/var/lib/clusterpilot-web/owner.json").stat().st_mode & 0o777) == 0o600,
          "review owner state permissions")


def rollback():
    for path, body in SWITCHES.items():
        if path.exists():
            check(path.read_bytes() == body, "different controller or UI release active")
    check(LINK.resolve() in (OLD_WEB, WEB), "different web release active")
    switch_pi(False)
    change_site(OLD_WEB)
    if any(p.exists() for p in SWITCHES):
        for path in SWITCHES:
            path.unlink(missing_ok=True)
        restart()
    verify()


def activate():
    check_release()
    check((BASE / "settings.json").read_bytes() == settings(), "controller configuration changed")
    publish()
    no_chat()
    arm(TIMER, Path(__file__).resolve())
    try:
        for path, body in SWITCHES.items():
            put(path, body)
        restart()
        switch_pi(True)
        change_site(WEB)
        verify()
    except Exception:
        rollback()
        raise


def confirm():
    check(LINK.resolve() == WEB and all(p.read_bytes() == data for p, data in SWITCHES.items()),
          "unexpected release")
    verify()
    disarm(TIMER)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    actions = dict(stage=stage, activate=activate, rollback=rollback, confirm=confirm, publish=publish)
    parser.add_argument("action", choices=actions)
    check(os.geteuid() == 0 and not BASE.stat().st_mode & 0o022 and BASE.stat().st_uid == 0,
          "root-owned release required")
    actions[parser.parse_args().action]()
