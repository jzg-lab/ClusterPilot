"""Switch just one preinstalled ClusterPilot service. Keep the old unit and files intact.

Copy this script with the selected binaries into a new root-owned release directory.
Run with python3 -B release.py B|C|A stage|activate|confirm|rollback. Stage and
activate are separate. Automatic rollback runs locally, independent of the SSH session.
"""
import argparse
from pathlib import Path
import json
import os
import pwd
import subprocess
import tempfile
import time


BASE = Path(__file__).resolve().parent
SYSTEM = Path("/etc/systemd/system")
NODES = {
    "B": ("clusterpilot-node", "/etc/clusterpilot/node/settings.json", "cp-node"),
    "C": ("clusterpilot-member-node", "/etc/clusterpilot-member/settings.json", "cp-member-node"),
    "A": ("clusterpilot-controller", "/etc/clusterpilot/controller/settings.json", "cp-controller"),
}


def check(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def cmd(*args):
    subprocess.run(args, check=True, timeout=60)


def put(path, content, mode=0o644, gid=0):
    fd, temp = tempfile.mkstemp(dir=path.parent)
    try:
        with os.fdopen(fd, "wb") as out:
            out.write(content)
            os.fchown(fd, 0, gid)
            os.fchmod(fd, mode)
            out.flush()
            os.fsync(fd)
        os.replace(temp, path)
    finally:
        Path(temp).unlink(missing_ok=True)


def stage_config(name, old, peer=None):
    if name == "A":
        agent = old["agents"]["management"]
        allowed = [n for n in ("B", "C", "Mac") if n in agent["nodes"]]
        agent["resource_nodes"] = allowed
        for n in allowed:
            target = old["nodes"][n]
            target["kind"] = "desktop" if n == "Mac" else "server"
            target["location"] = {"B": "香港", "C": "东京", "Mac": "本机"}[n]
        return old
    check(set(old) == {"listen", "audit_file", "cert_file", "key_file", "token_file"}, "expected legacy service")
    check(not Path(old["audit_file"] + ".policy").exists(), "policy floor already exists, review before migrating")
    old["node"] = name
    old["version"] = 1
    old["callers"] = [dict(source="A", agent="controller", token_file=old.pop("token_file"),
                           read_hostname=True, read_resources=True)]
    if peer is not None:
        check(name == "C" and peer.is_file(), "missing C service identity")
        old["callers"].append(dict(source="B", agent="observer", token_file=str(peer),
                                    read_hostname=True, read_resources=True))
    return old


def override(unit):
    return SYSTEM / (unit + ".service.d") / "60-clusterpilot-peer.conf"


def service_commands(name):
    unit = NODES[name][0]
    if name == "A":
        return {unit: f"{BASE}/clusterpilot controller {BASE}/settings.json",
                "clusterpilot-ui": f"{BASE}/clusterpilot-ui"}
    return {unit: f"{BASE}/clusterpilot-node {BASE}/settings.json"}


def dropin(line):
    return f"[Service]\nExecStart=\nExecStart={line}\n".encode()


def ui_dropin(base):
    return dropin(f"{base}/clusterpilot-ui") + f"Environment=CLUSTERPILOT_UI_ASSET_DIR={base}/ui\n".encode()


def pi_paths():
    return [(Path("/opt/clusterpilot/agent/clusterpilot.ts"), "clusterpilot.ts"),
            (Path("/opt/clusterpilot/bin/clusterpilot-agent"), "clusterpilot-agent")]


def prepare_pi():
    check((BASE / "clusterpilot.ts").is_file(), "missing Pi tools")
    previous = BASE / "previous"
    previous.mkdir(mode=0o700)
    for active, name in pi_paths():
        check(not active.is_symlink() and active.stat().st_uid == 0, "unexpected Pi installation")
        put(previous / name, active.read_bytes(), 0o600)
    wrapper = (previous / "clusterpilot-agent").read_bytes()
    check(wrapper.count(b"clusterpilot_hostname") == 1 and b"clusterpilot_resources" not in wrapper,
          "unexpected Pi tool list")
    put(BASE / "clusterpilot-agent", wrapper.replace(b"clusterpilot_hostname",
        b"clusterpilot_hostname,clusterpilot_resources,clusterpilot_candidates"), 0o700)


def switch_pi(forward):
    for active, name in pi_paths():
        before = (BASE / "previous" / name).read_bytes()
        after = (BASE / name).read_bytes()
        check(active.read_bytes() in (before, after), "external Pi update, review required")
        put(active, after if forward else before, active.stat().st_mode & 0o777, active.stat().st_gid)


def stage(name):
    _, original, account = NODES[name]
    for unit in service_commands(name):
        check(not override(unit).exists(), "a release is already active")
        cmd("systemctl", "is-active", unit)
    check(not (BASE / "settings.json").exists(), "already staged")
    cfg = json.loads(Path(original).read_text())
    peer = BASE / "caller.token" if name == "C" else None
    gid = pwd.getpwnam(account).pw_gid
    if peer:
        check(peer.is_file() and not peer.is_symlink(), "missing peer identity")
        os.chown(peer, 0, gid)
        peer.chmod(0o640)
    if name == "A":
        for f in ("clusterpilot-ui", "ui/static/app.js", "ui/static/scene.js", "ui/index.html", "ui/style.css",
                  "clusterpilot"):
            check((BASE / f).is_file(), "incomplete release")
        prepare_pi()
    else:
        check(os.access(BASE / "clusterpilot-node", os.X_OK), "missing executable")
    put(BASE / "settings.json", json.dumps(stage_config(name, cfg, peer)).encode(), 0o640, gid)
    print("staged", name)


def switch(name, forward):
    commands = service_commands(name)
    touched = []
    for unit, line in commands.items():
        path = override(unit)
        content = ui_dropin(BASE) if unit == "clusterpilot-ui" else dropin(line)
        if forward:
            check(not path.exists(), "already installed")
            path.parent.mkdir(mode=0o755, exist_ok=True)
            put(path, content)
        elif not path.exists():
            continue
        else:
            check(path.read_bytes() == content, "different release active")
            path.unlink()
        touched.append(unit)
    if name == "A" and not forward:
        switch_pi(False)
    if not touched:
        return
    cmd("systemctl", "daemon-reload")
    for unit in touched:
        cmd("systemctl", "restart", unit)
        time.sleep(1)
        cmd("systemctl", "is-active", unit)
    if name == "A" and forward:
        switch_pi(True)


def timer(name):
    return "clusterpilot-restore-" + name.lower()


def arm(name, script, *args):
    cmd("systemd-run", "--quiet", "--collect", "--on-active=12m", "--timer-property=AccuracySec=1s",
        "--unit=" + timer(name), "/usr/bin/python3", "-B", str(script), *args, "rollback")
    cmd("systemctl", "is-active", timer(name) + ".timer")


def disarm(name):
    cmd("systemctl", "is-active", timer(name) + ".timer")
    cmd("systemctl", "stop", timer(name) + ".timer")
    print("confirmed", name)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("name", choices=NODES)
    parser.add_argument("action", choices=("stage", "activate", "rollback", "confirm"))
    args = parser.parse_args()
    name = args.name
    check(os.geteuid() == 0 and BASE.stat().st_uid == 0 and not BASE.stat().st_mode & 0o022, "unsafe release")
    if args.action == "stage":
        stage(name)
    elif args.action == "activate":
        check(json.loads((BASE / "settings.json").read_text()).get("node", "A") == name, "wrong staged node")
        for unit in service_commands(name):
            check(not override(unit).exists(), "already installed")
        if name == "A":
            import sqlite3
            db = sqlite3.connect("file:/var/lib/clusterpilot-agent/web-chat.sqlite3?mode=ro", uri=True)
            check(not db.execute("SELECT 1 FROM turns WHERE state='working' LIMIT 1").fetchone(),
                  "wait for the current Pi conversation")
            db.close()
        arm(name, BASE / "release.py", name)
        try:
            switch(name, True)
        except Exception:
            switch(name, False)
            raise
    elif args.action == "confirm":
        for unit, line in service_commands(name).items():
            expected = ui_dropin(BASE) if unit == "clusterpilot-ui" else dropin(line)
            check(override(unit).read_bytes() == expected, "unexpected unit override")
            cmd("systemctl", "is-active", unit)
        disarm(name)
    else:
        switch(name, False)


if __name__ == "__main__":
    main()
