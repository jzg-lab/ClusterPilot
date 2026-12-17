"""Upgrade only the Mac's two user helpers. Keep report key, order and system mesh intact."""
import argparse
import hashlib
from ipaddress import IPv4Address
import json
import os
import re
from pathlib import Path
import socket
import sys
import subprocess
import tempfile
import time

import link_mac as links
import standby_peer as peers
from release import check

BASE, STANDBY = links.BASE, links.STANDBY
BIN, PROGRAM = "clusterpilot-links", "standby_peer.py"
CONFIG = BASE / "physical.json"
BACKUP = links.ROOT / "before-physical-v1"
LABEL = links.TARGET + "/" + links.LABEL
HERE = Path(__file__).resolve().parent


def write(path, data, mode):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        os.fchmod(f.fileno(), mode)
        f.write(data)
        f.flush()
        os.fsync(f.fileno())
    os.replace(f.name, path)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def checked(folder):
    check(not folder.is_symlink() and folder.is_dir() and folder.stat().st_uid == os.getuid()
          and not folder.stat().st_mode & 0o077, "check directory permissions")


def run(*args):
    return subprocess.run(args, check=True, capture_output=True, timeout=30).stdout


def manifest(folder, name, payload):
    files = [BIN, "link_mac.py"] if folder == BASE else ["release.py", PROGRAM]
    result = bytearray()
    for f in files:
        path = folder / f
        check(path.is_file() and not path.is_symlink() and path.stat().st_uid == os.getuid(),
              "check installed program")
        content = payload if f == name else path.read_bytes()
        result.extend(f"{digest(content)}  {f}\n".encode())
    return bytes(result)


def physical_sessions(rows, interfaces, endpoints):
    """Match only this helper's established peer sockets to physical IPv4 addresses."""
    addresses = {}
    interface = None
    for line in interfaces.splitlines():
        if line and not line[0].isspace():
            interface = line.partition(":")[0]
        if line.strip().startswith("inet "):
            addr = line.split()[1]
            addresses.setdefault(addr, set()).add(interface)
    physical = {addr for addr, names in addresses.items()
                if len(names) == 1 and re.fullmatch(r"en[0-9]+", next(iter(names)) or "")}
    sessions = set()
    name = None
    state = None
    for row in [*rows.splitlines(), "f"]:
        if row.startswith("f"):
            if name and state == "ESTABLISHED":
                origin, _, target = name.partition("->")
                if origin.rpartition(":")[0] in physical:
                    sessions.add(target)
            name, state = None, None
        elif row.startswith("n"):
            name = row[1:]
        elif row.startswith("TST="):
            state = row[4:]
    return {role: peer in sessions for role, peer in endpoints.items()}


def inspect_sockets():
    # Keep raw lsof, interface addresses and the local inventory off stdout.
    pids = [line.split()[0] for line in run("launchctl", "list").decode().splitlines()
            if line.split() and line.split()[-1] == links.LABEL]
    check(len(pids) == 1 and pids[0].isdecimal(), "review running Mac assistant")
    cfg = json.loads((STANDBY / "endpoints.json").read_bytes())
    primary, standby = peers.expected("Mac", cfg)
    check(not CONFIG.is_symlink() and CONFIG.stat().st_uid == os.getuid()
          and not CONFIG.stat().st_mode & 0o077, "unexpected Mac inventory")
    manager = str(IPv4Address(json.loads(CONFIG.read_bytes())["manager"]))
    endpoints = {"B": next(iter(primary)).split("://")[1], "D": standby.split("://")[1], "A": manager + ":443"}
    rows = run("/usr/sbin/lsof", "-nP", "-a", "-p", pids[0], "-i4TCP", "-F", "nT").decode()
    observed = physical_sessions(rows, run("/sbin/ifconfig").decode(), endpoints)
    print("physical sockets observed", json.dumps(observed))


def verify():
    for folder, name in [(BASE, BIN), (STANDBY, PROGRAM)]:
        checked(folder)
        check(manifest(folder, name, (folder / name).read_bytes()) == (folder / "SHA256SUMS").read_bytes(),
              "unexpected installed files")
    print(run(sys.executable, "-B", BASE / "link_mac.py", "verify").decode().strip())
    print(run(sys.executable, "-B", STANDBY / PROGRAM, "Mac", "verify").decode().strip())
    if os.path.lexists(CONFIG):
        inspect_sockets()


def activate(stage):
    verify()
    checked(stage.parent)
    check(not os.path.lexists(CONFIG) and not os.path.lexists(BACKUP), "check existing physical deployment")
    check((stage / "link_mac.py").read_bytes() == (BASE / "link_mac.py").read_bytes()
          and (HERE / "release.py").read_bytes() == (STANDBY / "release.py").read_bytes(), "different release")
    binary = (stage / BIN).read_bytes()
    script = (HERE / PROGRAM).read_bytes()
    check(manifest(BASE, BIN, binary) == (stage / "SHA256SUMS").read_bytes(), "review stage")
    for s in peers.PHYSICAL.values():
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", int(s.rsplit(":", 1)[1])))
    endpoints = json.loads((STANDBY / "endpoints.json").read_bytes())
    original, standby = peers.expected("Mac", endpoints)
    check(set(peers.connections("Mac")) == original | {standby}, "review previous contacts")
    addr = (Path.home() / ".clusterpilot-ui" / "target").read_text().strip().split("@")[-1]
    ip = IPv4Address(addr)
    check(ip.is_global and not ip.is_multicast and addr not in endpoints.values(), "review A address")
    config = json.dumps({"manager": addr}, separators=(",", ":")).encode()
    BACKUP.mkdir(mode=0o700)
    for folder, name in [(BASE, BIN), (STANDBY, PROGRAM)]:
        write(BACKUP / name, (folder / name).read_bytes(), 0o600)
        write(BACKUP / (name + ".sums"), (folder / "SHA256SUMS").read_bytes(), 0o600)
    write(BACKUP / "installed.json", json.dumps([digest(x) for x in (binary, script, config)]).encode(), 0o600)
    try:
        write(STANDBY / PROGRAM, script, 0o644)
        write(STANDBY / "SHA256SUMS", manifest(STANDBY, PROGRAM, script), 0o644)
        write(CONFIG, config, 0o600)
        write(BASE / BIN, binary, 0o755)
        write(BASE / "SHA256SUMS", manifest(BASE, BIN, binary), 0o644)
        run("launchctl", "kickstart", "-k", LABEL)
        for _ in range(28):
            if set(peers.connections("Mac")) == original | {standby} | set(peers.PHYSICAL.values()):
                verify()
                return
            time.sleep(1)
        raise RuntimeError("no new contacts observed")
    except BaseException:
        restore()
        raise


def restore():
    checked(BACKUP)
    post = json.loads((BACKUP / "installed.json").read_bytes())
    if os.path.lexists(CONFIG):
        check(not CONFIG.is_symlink() and digest(CONFIG.read_bytes()) == post[2], "check local inventory")
    for i, (folder, name) in enumerate([(BASE, BIN), (STANDBY, PROGRAM)]):
        checked(folder)
        before, after = (BACKUP / name).read_bytes(), (folder / name).read_bytes()
        saved = (BACKUP / (name + ".sums")).read_bytes()
        check((before == after or digest(after) == post[i]) and manifest(folder, name, before) == saved
              and (folder / "SHA256SUMS").read_bytes() in (saved, manifest(folder, name, after)),
              "later change, review manually")
    run("launchctl", "bootout", LABEL)
    try:
        for url in peers.PHYSICAL.values():
            if url in peers.connections("Mac"):
                peers.cli("Mac", "connector", "remove", url, read=False)
        check(not set(peers.PHYSICAL.values()).intersection(peers.connections("Mac")), "review removal")
        CONFIG.unlink(missing_ok=True)
        for folder, name in [(BASE, BIN), (STANDBY, PROGRAM)]:
            write(folder / name, (BACKUP / name).read_bytes(), 0o755 if name == BIN else 0o644)
            write(folder / "SHA256SUMS", (BACKUP / (name + ".sums")).read_bytes(), 0o644)
    finally:
        run("launchctl", "bootstrap", links.TARGET, links.PLIST)
    verify()


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["activate", "verify", "rollback"])
    parser.add_argument("--stage", type=Path)
    args = parser.parse_args()
    check(sys.platform == "darwin" and os.getuid() != 0, "Mac user only")
    try:
        if args.action == "activate":
            check(args.stage and args.stage.is_absolute(), "provide build_links_legacy.sh mac folder")
            activate(args.stage)
        elif args.action == "rollback":
            restore()
        else:
            verify()
    except (OSError, ValueError, subprocess.SubprocessError, KeyError) as exc:
        raise SystemExit("review Mac operation: " + type(exc).__name__) from None
