"""In-place release for the existing A r3/web3, B and C r1 topology only.

Never provision identities on another host. The signing seed is created and
consumed on A. C needs only stdout of 'A public' on the verified admin channel.
"""

import argparse
import base64
from contextlib import closing
import json
import os
from pathlib import Path
import pwd
import sqlite3
import subprocess
import sys
import time

from release import BASE, SYSTEM, NODES, arm, check, cmd, disarm, dropin, override, pi_paths, put

SITE = Path("/opt/clusterpilot-web")
WEB = BASE.with_name("20261213-web4")
OLD_WEB = BASE.with_name("20261213-web3")
OLD = BASE.with_name("20261213-r3")
FIRST = BASE.with_name("20261213-r1")
SEED = Path("/etc/clusterpilot/read-window.seed")
PUB = BASE / "window.pub"
CONTROL = "clusterpilot-controller"
PAGE = "clusterpilot-ui"
GATEWAY = "clusterpilot-web"
PEER = "clusterpilot-peer"
CURRENT = BASE / "settings.json"
NEXT = "90-clusterpilot-continuity.conf"
SCOPE = dict(source="B", agent="observer", node="C", version=2, read_hostname=True, read_resources=True)


def previous(role):
    return OLD if role == "A" else FIRST


def verify_directory(directory):
    check(
        directory.resolve() == directory
        and directory.stat().st_uid == 0
        and not directory.stat().st_mode & 0o022,
        "expected root-owned release",
    )
    subprocess.run(["sha256sum", "--quiet", "-c", "SHA256SUMS"], cwd=directory, check=True, timeout=30)


def get(path):
    check(
        path.is_file()
        and not path.is_symlink()
        and path.stat().st_uid == 0
        and not path.stat().st_mode & 0o022,
        "unexpected local settings owner or permissions",
    )
    return json.loads(path.read_bytes())


def floor(config):
    return json.loads(Path(config["audit_file"] + ".policy").read_bytes())


def units(role):
    if role == "A":
        return {
            CONTROL: dropin(f"{BASE}/clusterpilot controller {CURRENT}")
            + f"LoadCredential=read-window:{SEED}\n".encode(),
            PAGE: dropin(f"/usr/bin/python3 -B {BASE}/ui/server.py"),
        }
    names = {NODES[role][0]: dropin(f"{BASE}/clusterpilot-node {CURRENT}")}
    if role == "B":
        names[PEER] = dropin(f"{BASE}/clusterpilot controller {FIRST}/source.json")
    return names


def changes(role):
    return {override(u).with_name(NEXT): text for u, text in units(role).items()}


def preflight(role):
    verify_directory(BASE)
    verify_directory(previous(role))
    for unit in units(role):
        cmd("systemctl", "is-active", unit)
    check(all(not p.exists() and not p.is_symlink() for p in changes(role)), "release already active")
    if role == "A":
        from owner_view import TURNS

        for site in (OLD_WEB, WEB):
            verify_directory(site)
            check(
                (site / "clusterpilot-web.service").read_bytes()
                == (SYSTEM / (GATEWAY + ".service")).read_bytes(),
                "domain unit changed",
            )
        check(SITE.is_symlink() and SITE.resolve() == OLD_WEB, "unknown domain release")
        cmd("systemctl", "is-active", GATEWAY)
        for path, filename in pi_paths():
            check(
                path.stat().st_uid == 0
                and not path.is_symlink()
                and path.read_bytes() == (OLD / filename).read_bytes(),
                "unexpected Pi extension or wrapper",
            )
        for unit, line in (
            (CONTROL, f"{OLD}/clusterpilot controller {OLD}/settings.json"),
            (PAGE, f"/usr/bin/python3 -B {OLD}/ui/server.py"),
        ):
            check(
                override(unit).with_name("80-clusterpilot-project.conf").read_bytes() == dropin(line),
                "unexpected service release",
            )
        with closing(sqlite3.connect(TURNS, uri=True)) as db:
            check(
                not db.execute("SELECT 1 FROM turns WHERE state='working' LIMIT 1").fetchone(),
                "wait for Pi",
            )
    else:
        cfg = get(FIRST / "settings.json")
        check(
            override(NODES[role][0]).read_bytes()
            == dropin(f"{FIRST}/clusterpilot-node {FIRST}/settings.json")
            and cfg["node"] == role
            and cfg["version"] == 1
            and floor(cfg)["version"] == 1,
            "changed node policy",
        )
        if role == "B":
            check(
                f"ExecStart={FIRST}/clusterpilot controller {FIRST}/source.json"
                in (SYSTEM / (PEER + ".service")).read_text()
                and get(FIRST / "source.json")["source"] == "B",
                "unexpected B caller",
            )


def expected(role):
    cfg = get(previous(role) / "settings.json")
    if role == "A":
        check(
            cfg.get("source", "A") == "A"
            and "read_windows" not in cfg
            and "read_window_seed_file" not in cfg
            and cfg["agents"]["management"]["project_nodes"] == {"ClusterPilot": ["Mac"]},
            "review A configuration",
        )
        cfg["read_window_seed_file"] = "/run/credentials/clusterpilot-controller.service/read-window"
        cfg["read_windows"] = [SCOPE]
    if role == "C":
        check(len(cfg["callers"]) == 2, "review C grants")
        a, b = cfg["callers"]
        check(
            (a["source"], a["agent"]) == ("A", "controller")
            and b
            == dict(
                source="B",
                agent="observer",
                read_hostname=True,
                read_resources=True,
                token_file=b["token_file"],
            ),
            "review C callers",
        )
        key = PUB.read_bytes().strip()
        check(len(base64.b64decode(key, validate=True)) == 32, "bad verification key")
        b.update(read_window_key=key.decode("ascii"), require_deadline=True)
        cfg["version"] = 2
    return cfg


def save_config(role, path, cfg):
    put(path, json.dumps(cfg).encode(), 0o640, pwd.getpwnam(NODES[role][2]).pw_gid)


def stage(role):
    preflight(role)
    check(not CURRENT.exists(), "already staged")
    if role == "A":
        from owner_view import publish

        check(not SEED.exists() and not PUB.exists(), "existing read-window identity")
        cfg = expected(role)
        pub = subprocess.check_output([BASE / "clusterpilot", "read-keygen", SEED], timeout=10)
        check(
            len(base64.b64decode(pub.strip(), validate=True)) == 32 and not SEED.stat().st_mode & 0o077,
            "unsafe seed",
        )
        put(PUB, pub)
        publish()
    elif role == "C":
        check(not PUB.exists(), "already pinned")
        pub = sys.stdin.buffer.read(128)
        check(len(base64.b64decode(pub.strip(), validate=True)) == 32, "bad verification key")
        put(PUB, pub)
        cfg = expected(role)
        # Failure recovery may never bring back the old unlimited B grant.
        recovery = get(FIRST / "settings.json")
        recovery.update(version=3, callers=[recovery["callers"][0]])
        save_config(role, BASE / "recovery.json", recovery)
    else:
        cfg = expected(role)
    save_config(role, CURRENT, cfg)
    print("staged", role)


def site(target):
    check(SITE.is_symlink() and SITE.resolve() in (WEB, OLD_WEB), "unexpected domain release")
    if SITE.resolve() != target:
        temp = SITE.with_name(".clusterpilot-web4-" + str(os.getpid()))
        temp.symlink_to(target)
        os.replace(temp, SITE)
        cmd("systemctl", "restart", GATEWAY)


def extension(target):
    live, name = pi_paths()[0]
    check(
        live.stat().st_uid == 0
        and not live.is_symlink()
        and live.read_bytes() in ((BASE / name).read_bytes(), (OLD / name).read_bytes()),
        "Pi extension changed",
    )
    put(live, (target / name).read_bytes(), live.stat().st_mode & 0o777, live.stat().st_gid)


def restart(role):
    cmd("systemctl", "daemon-reload")
    cmd("systemctl", "restart", *units(role))
    time.sleep(1)
    for unit in units(role):
        cmd("systemctl", "is-active", unit)


def rollback(role):
    for path, data in changes(role).items():
        if path.exists():
            check(path.read_bytes() == data, "refuse to replace a later release")
    if role == "A":
        extension(OLD)
        site(OLD_WEB)
    if role == "C" and floor(get(CURRENT))["version"] >= 2:
        cfg = get(CURRENT)
        recovery = get(BASE / "recovery.json")
        check(
            floor(cfg)["version"] == 2
            and get(CURRENT) == expected(role)
            and recovery == dict(cfg, version=3, callers=[cfg["callers"][0]]),
            "check higher policy before rollback",
        )
        # Normalize the policy file with the new reader first. The old binary
        # cannot deserialize a saved signed window, even with a higher version.
        switch = next(iter(changes(role)))
        for release in (BASE, FIRST):
            put(switch, dropin(f"{release}/clusterpilot-node {BASE}/recovery.json"))
            restart(role)
            check(floor(cfg)["version"] == 3, "recovery policy missing")
        print("A only, B remains disabled, policy v3")
        return
    for path in changes(role):
        path.unlink(missing_ok=True)
    restart(role)


def verify(role):
    for path, data in changes(role).items():
        check(path.read_bytes() == data, "unexpected drop-in")
    for unit in units(role):
        cmd("systemctl", "is-active", unit)
    check(get(CURRENT) == expected(role), "configuration changed")
    if role == "A":
        cmd("systemctl", "is-active", GATEWAY)
        check(
            SITE.resolve() == WEB
            and (Path("/var/lib/clusterpilot-web/owner.json").stat().st_mode & 0o777) == 0o600,
            "review browser state",
        )
        check(pi_paths()[0][0].read_bytes() == (BASE / "clusterpilot.ts").read_bytes(), "tool change")
    else:
        check(floor(get(CURRENT))["version"] == get(CURRENT)["version"], "policy did not apply")


def activate(role):
    preflight(role)
    check(get(CURRENT) == expected(role), "settings changed since staging")
    if role == "A":
        from owner_view import publish

        publish()
    arm("continuity-" + role, Path(__file__).resolve(), role)
    try:
        for path, data in changes(role).items():
            path.parent.mkdir(exist_ok=True, mode=0o755)
            put(path, data)
        restart(role)
        if role == "A":
            extension(BASE)
            site(WEB)
        verify(role)
    except Exception:
        rollback(role)
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("role", choices=NODES)
    parser.add_argument(
        "action", choices=["stage", "activate", "confirm", "rollback", "public", "verify", "publish"]
    )
    role, action = vars(parser.parse_args()).values()
    check(os.geteuid() == 0 and BASE == Path("/opt/clusterpilot-releases/20261213-r4"), "wrong release")
    os.umask(0o077)
    if action == "public":
        check(role == "A", "signer on A only")
        sys.stdout.buffer.write(PUB.read_bytes())
    elif action == "stage":
        stage(role)
    elif action == "activate":
        activate(role)
    elif action == "rollback":
        rollback(role)
    else:
        verify(role)
        if action == "confirm":
            if role in ("A", "C"):
                check_window(role)
            disarm("continuity-" + role)
        elif action == "publish":
            check(role == "A", "receipt publication on A only")
            from owner_view import publish

            publish()


def check_window(role):
    if role == "A":
        from check_owner import api

        rows = next(n["read_windows"] for n in api("inventory")["nodes"] if n["id"] == "C")
        row = rows[0]
        check(
            len(rows) == 1
            and row["scope"] == SCOPE
            and row["result"] == "ok"
            and row["read_until_unix"] - row["confirmed_unix"] == 604800,
            "confirmation pending",
        )
        print("window confirmed", row["confirmed_id"], row["read_until_unix"])
    else:
        record = floor(get(CURRENT))["windows"]["grants"]["B/observer"]["grant"]
        check(
            record["expires_unix"] - record["issued_unix"] == 604800
            and all(record[k] == v for k, v in SCOPE.items())
            and record["expires_unix"] > time.time(),
            "no active B grant",
        )
        print("C has received window", record["expires_unix"])


if __name__ == "__main__":
    main()
