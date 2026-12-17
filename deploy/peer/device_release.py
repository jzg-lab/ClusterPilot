"""Install the B -> C protected read path. Only public keys and signed rosters cross hosts."""
import argparse
import base64
from contextlib import closing
import copy
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import pwd
import socket
import sqlite3
import stat
import subprocess as sp
import sys
import time
from urllib.parse import urlsplit

FEED = Path("/var/lib/clusterpilot-device-feed")
ROOT = Path("/var/lib/clusterpilot-device-authority")
ROSTER = "current.signed"
SIGNER = "cp-device-signer"
from release import BASE, NODES, SYSTEM, arm, check, cmd, disarm, dropin, override, put

RELEASE = Path("/opt/clusterpilot-releases/20261213-r7")
R1 = RELEASE.with_name("20261213-r1")
R4 = RELEASE.with_name("20261213-r4")
R6 = RELEASE.with_name("20261213-r6")
NETWORK = "clusterpilot-server-reads-v1"
PORT = 17416
TARGET = 7411
UNIT = "clusterpilot-device-renew"
BINARY = BASE / "clusterpilot-device"
ORIGINAL = R4 / "settings.json"
NEXT = BASE / "settings.json"
RECOVERY = BASE / "management.json"
SOURCE = BASE / "source.json"
PEER = "clusterpilot-peer"
LABEL = "98-clusterpilot-devices.conf"
SCOPE = dict(source="B", agent="observer", node="C", version=2, read_hostname=True, read_resources=True)
MEMBERS = ("B", "C")
ROUTE = dict(source="B", target="C", service="node-read-v1")


def public(value):
    binary = base64.b64decode(value, validate=True)
    check(len(binary) == 32 and binary != bytes(32) and base64.b64encode(binary).decode() == value,
          "expected canonical device public key")
    return value


def configs(role, original, key=None, source=None):
    """Pure transform. Only an unchanged, explicitly limited scope can be migrated."""
    cfg = copy.deepcopy(original)
    if role == "A":
        check(cfg.get("read_windows") == [SCOPE] and "device_roster" not in cfg
              and set(MEMBERS) <= set(cfg["nodes"]), "review A permissions")
        cfg["read_windows"] = [dict(SCOPE, version=3)]
        cfg["device_roster"] = dict(file=str(FEED / ROSTER), recipients=["C", "B"])
        return {NEXT: cfg}
    check(role in MEMBERS and cfg["node"] == role and cfg["version"] == (2 if role == "C" else 1)
          and "device_reads" not in cfg and "device_client" not in cfg, "review node")
    origin = cfg["callers"]
    check(len(origin) == (2 if role == "C" else 1) and origin[0]["source"] == "A"
          and origin[0]["agent"] == "controller", "review management")
    state = Path("/var/lib") / NODES[role][0]
    ip, port = cfg["listen"].split(":")
    check(Path(cfg["audit_file"]).parent == state and int(port) == TARGET and private(ip),
          "review node binding")
    cfg["version"] += 1
    safe = dict(cfg, version=cfg["version"] + 1, callers=origin[:1])
    pin = dict(directory=str(state / "device"), network=NETWORK, authority=public(key))
    rows = {NEXT: cfg, RECOVERY: safe}
    if role == "C":
        b = origin[1]
        check(set(b) == {"source", "agent", "token_file", "read_window_key", "read_hostname",
                         "read_resources", "require_deadline"} and b["source"] == "B"
              and b["agent"] == "observer" and b["read_window_key"]
              and b["read_hostname"] is b["read_resources"] is b["require_deadline"] is True,
              "review C grants")
        cfg["device_reads"] = dict(**pin, listen=TARGET, shared=True, source="B")
    else:
        src = copy.deepcopy(source)
        check(src["source"] == "B" and set(src["nodes"]) == {"C"} and set(src["agents"]) == {"observer"}
              and src["agents"]["observer"]["nodes"] == ["C"]
              and src["agents"]["observer"]["resource_nodes"] == ["C"], "review B caller")
        endpoint = src["nodes"]["C"]
        url = urlsplit(endpoint["endpoint"])
        dest = endpoint["private_ip"]
        check(private(dest) and ip != dest and url.scheme == "https" and url.port == TARGET
              and url.hostname and url.netloc == f"{url.hostname}:{TARGET}"
              and not url.path and not url.query and not url.fragment
              and set(endpoint["agent_token_files"]) == {"observer"}, "review C endpoint")
        cfg["device_client"] = dict(**pin, target="C", listen=PORT, remote=f"{dest}:{TARGET}")
        endpoint.update(endpoint=f"https://{url.hostname}:{PORT}", private_ip="127.0.0.1")
        rows[SOURCE] = src
    return rows


def private(ip):
    address = ipaddress.IPv4Address(ip)
    return any(address in ipaddress.ip_network(cidr) for cidr in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"))


def protected(file):
    s = file.lstat()
    check(stat.S_ISREG(s.st_mode) and not s.st_mode & 0o022 and s.st_uid == 0
          and file.resolve(strict=True) == file, "review protected file")
    return file.read_bytes()


def get(file):
    return json.loads(protected(file))


def verify_directory(folder):
    s = folder.lstat()
    check(stat.S_ISDIR(s.st_mode) and s.st_uid == 0 and not s.st_mode & 0o022
          and folder.resolve(strict=True) == folder, "review release directory")
    protected(folder / "SHA256SUMS")
    sp.run(["sha256sum", "--quiet", "-c", "SHA256SUMS"], cwd=folder, check=True, timeout=30,
           capture_output=True)


def account(role):
    return SIGNER if role == "A" else NODES[role][2]


def store(role):
    return ROOT / "authority" if role == "A" else Path("/var/lib") / NODES[role][0] / "device"


def device(role, command, *args):
    return json.loads(sp.run(["runuser", "-u", account(role), "--", BINARY, command, store(role), *args],
                             check=True, stdin=sp.DEVNULL, capture_output=True, timeout=15).stdout)


def identity(role):
    path = store(role)
    uid = pwd.getpwnam(account(role)).pw_uid
    for part in (path, path / "identity.json", path / "private.pk8", path / "public.key"):
        s = part.lstat()
        check(part.resolve(strict=True) == part and s.st_uid == uid and not s.st_mode & 0o077
              and (stat.S_ISDIR(s.st_mode) if part == path else stat.S_ISREG(s.st_mode) and s.st_nlink == 1),
              "review device ownership")
    obj = json.loads((path / "identity.json").read_bytes())
    check(obj["network"] == NETWORK and obj["local"] == (None if role == "A" else role)
          and public(obj["public"]) == (path / "public.key").read_text()
          and (public(obj["root"]) == obj["public"]) == (role == "A"), "review local device")
    return obj


def plan(role):
    return configs(role, get(ORIGINAL), None if role == "A" else identity(role)["root"],
                   get(R1 / "source.json") if role == "B" else None)


def managed(role, safe=False):
    settings = RECOVERY if safe else NEXT
    line = "clusterpilot controller" if role == "A" else "clusterpilot-node"
    paths = {override(NODES[role][0]).with_name(LABEL): dropin(f"{BASE}/{line} {settings}")}
    if role == "B" and not safe:
        paths[override(PEER).with_name(LABEL)] = dropin(f"{BASE}/clusterpilot controller {SOURCE}")
    return paths


def units(role):
    return [NODES[role][0]] + ([PEER] if role == "B" else [])


def active(unit, current):
    pid = int(sp.check_output(["systemctl", "show", unit, "-p", "MainPID", "--value"], timeout=8))
    check(pid > 1 and Path(f"/proc/{pid}/exe").resolve(strict=True) == current, "unexpected service")
    sp.run(["systemctl", "is-active", "--quiet", unit], check=True, timeout=8)


def scope(role, before=True):
    for unit in units(role):
        caller = unit in (NODES["A"][0], PEER)
        old = "96-clusterpilot-transport.conf" if caller else "90-clusterpilot-continuity.conf"
        settings = R1 / "source.json" if unit == PEER else ORIGINAL
        previous = R6 / "clusterpilot" if caller else R4 / "clusterpilot-node"
        expected = dropin(f"{previous} " + ("controller " if caller else "") + str(settings))
        path = override(unit).with_name(LABEL)
        check(protected(path.with_name(old)) == expected and not path.is_symlink()
              and all(f.name <= (old if before else LABEL) for f in path.parent.glob("*.conf")),
              "review service drop-ins")
        if before:
            active(unit, previous)
    if role in MEMBERS and before:
        cfg = get(ORIGINAL)
        floor = json.loads(Path(cfg["audit_file"] + ".policy").read_bytes())
        check(floor["version"] == cfg["version"] and floor["node"] == role, "review existing floor")
    if role == "A" and before:
        with closing(sqlite3.connect("file:/var/lib/clusterpilot-agent/web-chat.sqlite3?mode=ro", uri=True)) as db:
            check(not db.execute("SELECT 1 FROM turns WHERE state='working' LIMIT 1").fetchone(), "Pi working")
    if role == "B" and before:
        with socket.socket() as test:
            test.bind(("127.0.0.1", PORT))


def signer_setup():
    try:
        user = pwd.getpwnam(SIGNER)
    except KeyError:
        check(not ROOT.exists() and not FEED.exists(), "review authority paths")
        cmd("useradd", "--system", "--user-group", "--no-create-home", "--home-dir", "/nonexistent",
            "--shell", "/usr/sbin/nologin", SIGNER)
        user = pwd.getpwnam(SIGNER)
    check(user.pw_uid > 0 and user.pw_shell == "/usr/sbin/nologin" and user.pw_dir == "/nonexistent"
          and os.getgrouplist(SIGNER, user.pw_gid) == [user.pw_gid], "review service user")
    for folder, gid, mode in [(ROOT, user.pw_gid, 0o700), (FEED, pwd.getpwnam("cp-controller").pw_gid, 0o2750)]:
        if not folder.exists():
            folder.mkdir(mode=0o700)
            os.chown(folder, user.pw_uid, gid)
            folder.chmod(mode)
        s = folder.lstat()
        check(folder.resolve() == folder and stat.S_ISDIR(s.st_mode) and s.st_uid == user.pw_uid
              and s.st_gid == gid and stat.S_IMODE(s.st_mode) == mode, "review signing directories")


def init(role):
    scope(role)
    if role == "A":
        signer_setup()
        if not store(role).exists():
            check(not (FEED / ROSTER).exists(), "review missing authority")
            device(role, "authority", NETWORK)
    else:
        key = public(sys.stdin.buffer.read(100).decode())
        root_file = BASE / "authority.pub"
        if not root_file.exists():
            put(root_file, key.encode())
        check(protected(root_file) == key.encode(), "authority mismatch")
        if not store(role).exists():
            device(role, "enroll", NETWORK, role, root_file)
        check(identity(role)["root"] == key, "unexpected authority")
    return identity(role)["public"]


def issue(role):
    check(role == "A", "A only")
    scope(role)
    item = json.loads(sys.stdin.buffer.read(2048))
    end = item["expires_unix"]
    start = int(time.time()) - 2
    check(type(end) is int and start + 604800 < end <= start + 366 * 86400
          and set(item) == {"B", "C", "expires_unix"}, "review absolute member expiry")
    keys = [identity(role)["public"], public(item["B"]), public(item["C"])]
    check(len(set(keys)) == 3, "distinct public keys required")
    policy = dict(network=NETWORK, version=1, issued_unix=start, expires_unix=start + 604800,
                  devices=[dict(id=k, public=item[k], expires_unix=end) for k in MEMBERS], routes=[ROUTE])
    file = BASE / "first.json"
    if not file.exists():
        put(file, json.dumps(policy).encode(), 0o640, pwd.getpwnam(SIGNER).pw_gid)
    first = get(file)
    check(first == dict(policy, issued_unix=first["issued_unix"], expires_unix=first["expires_unix"])
          and first["expires_unix"] > start, "review initial plan")
    if not (store(role) / ROSTER).exists():
        device(role, "sign", file)
    current = device(role, "check")
    check(current["version"] == 1 and json.loads((store(role) / ROSTER).read_bytes())["body"]["roster"] == first,
          "review existing signed decision")


def install_renew():
    for suffix in ("service", "timer"):
        source = "device-renew." + suffix + (".in" if suffix == "service" else "")
        expected = protected(BASE / source).replace(b"@BASE@", str(BASE).encode())
        path = SYSTEM / (UNIT + "." + suffix)
        if not path.exists():
            put(path, expected)
        check(protected(path) == expected, "different renewal service")
    cmd("systemctl", "daemon-reload")
    cmd("systemctl", "start", UNIT + ".service")
    cmd("systemctl", "enable", "--now", UNIT + ".timer")
    cmd("systemctl", "is-active", UNIT + ".timer")


def check_device(role, initial=False):
    local = identity(role)
    status = device(role, "check")
    signed = (store(role) / ROSTER).read_bytes()
    roster = json.loads(signed)["body"]["roster"]
    check(roster["version"] == status["version"] and roster["network"] == NETWORK, "device state changed")
    if initial:
        check(roster["routes"] == [ROUTE] and sorted(m["id"] for m in roster["devices"]) == ["B", "C"]
              and roster["expires_unix"] > time.time() + 3600
              and all(m["expires_unix"] > time.time() + 3600 for m in roster["devices"]),
              "expected approved read route")
        if role != "A":
            check(any(m["id"] == role and m["public"] == local["public"] for m in roster["devices"]),
                  "local device unlisted")
        else:
            check(roster["devices"] == get(BASE / "first.json")["devices"], "unexpected device change")
    if role == "A":
        check((FEED / ROSTER).read_bytes() == signed, "feed differs")
        sp.run(["systemctl", "is-active", "--quiet", UNIT + ".timer"], check=True, timeout=6)
    return dict(status, sha256=hashlib.sha256(signed).hexdigest())


def apply(role):
    check(role in MEMBERS, "device only")
    scope(role)
    raw = sys.stdin.buffer.read(65537)
    check(0 < len(raw) <= 65536, "bad publication length")
    tmp = BASE / "first.signed"
    put(tmp, raw, 0o640, pwd.getpwnam(account(role)).pw_gid)
    device(role, "apply", tmp)
    check((store(role) / ROSTER).read_bytes() == raw, "different local roster")
    check_device(role, True)


def stage(role, create):
    scope(role)
    check_device(role, True)
    for file, values in plan(role).items():
        gid = 0 if file == SOURCE else pwd.getpwnam(NODES[role][2]).pw_gid
        if create and not file.exists():
            put(file, json.dumps(values).encode(), 0o644 if file == SOURCE else 0o640, gid)
        check(get(file) == values, "different staged settings")
    check(sp.check_output(["timedatectl", "show", "-p", "NTPSynchronized", "--value"],
                          timeout=5).strip() == b"yes", "confirm time sync")


def check_active(role, initial=False):
    scope(role, False)
    for path, content in managed(role).items():
        check(protected(path) == content, "unexpected device service override")
    for file, values in plan(role).items():
        check(get(file) == values, "review settings")
    for unit in units(role):
        active(unit, BASE / ("clusterpilot" if unit in (PEER, NODES["A"][0]) else "clusterpilot-node"))
    if role in MEMBERS:
        cfg = get(NEXT)
        floor = json.loads(Path(cfg["audit_file"] + ".policy").read_bytes())
        check(floor["version"] == cfg["version"] and floor["node"] == role
              and (role == "B" or floor.get("device_required") is True), "review applied policy")
    return check_device(role, initial)


def restart(role):
    cmd("systemctl", "daemon-reload")
    for unit in units(role):
        cmd("systemctl", "restart", unit)
    time.sleep(1)


def rollback(role):
    # Neither node may lower its policy version. C stays A-only even if its
    # read-window file was already migrated or the device directory is lost.
    scope(role, False)
    paths = managed(role)
    recovery = managed(role, True) if role in MEMBERS else {}
    for path, content in paths.items():
        if path.exists():
            check(protected(path) in (content, recovery.get(path)), "newer operator change")
    if not any(p.exists() for p in paths):
        return
    if role in MEMBERS:
        old = get(ORIGINAL)
        safe = get(RECOVERY)
        check(safe == dict(old, version=old["version"] + 2, callers=old["callers"][:1])
              and safe["callers"][0]["source"] == "A" and safe["callers"][0]["agent"] == "controller",
              "review recovery")
        floor = json.loads(Path(old["audit_file"] + ".policy").read_bytes())
        check(floor["version"] <= safe["version"], "newer policy, review")
    for path in paths:
        if path in recovery:
            put(path, recovery[path])
        else:
            path.unlink(missing_ok=True)
    restart(role)
    for unit in units(role):
        active(unit, (R6 / "clusterpilot") if unit in (PEER, NODES["A"][0]) else BASE / "clusterpilot-node")
    if role in MEMBERS:
        check(json.loads(Path(old["audit_file"] + ".policy").read_bytes())["version"] == safe["version"],
              "review recovery floor")


def run(role, action):
    check(os.geteuid() == 0 and BASE == RELEASE, "wrong installation path")
    os.umask(0o077)
    for folder in [BASE, R4] + ([R6] if role != "C" else []) + ([R1] if role == "B" else []):
        verify_directory(folder)
    label = "devices-" + role.lower()
    if action == "prepare":
        scope(role)
    elif action == "init":
        check(not sys.stdout.isatty(), "use private pipe")
        sys.stdout.write(init(role))
        return
    elif action == "issue":
        issue(role)
    elif action == "enable":
        check(role == "A", "only A signs")
        scope(role)
        install_renew()
        check_device(role, True)
    elif action == "export":
        check(role == "A" and not sys.stdout.isatty(), "use private pipe on A")
        check_device(role)
        sys.stdout.buffer.write((FEED / ROSTER).read_bytes())
        return
    elif action == "apply":
        apply(role)
    elif action == "stage":
        stage(role, True)
    elif action == "activate":
        stage(role, False)
        arm(label, Path(__file__).resolve(), role)
        try:
            for path, content in managed(role).items():
                put(path, content)
            restart(role)
            check_active(role, True)
        except Exception:
            rollback(role)
            raise
    elif action == "rollback":
        rollback(role)
    elif action in ("confirm", "verify"):
        report = check_active(role, action == "confirm")
        if action == "confirm":
            disarm(label)
        print(json.dumps(report))
    print(role, action, "ok")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("role", choices=NODES)
    p.add_argument("action", choices=("prepare", "init", "issue", "enable", "export", "apply",
                                      "stage", "activate", "rollback", "verify", "confirm"))
    args = p.parse_args()
    run(args.role, args.action)
