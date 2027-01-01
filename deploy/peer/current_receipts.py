"""On A only, validate the r7 controller and its paired gateway before publishing B/C history.

The archived r4 release expects web4 and must retain that invariant during
an install or rollback. The current snapshot is written by its original
bounded, owner-only exporter, with no controller, network or UI restart.
"""
import argparse
import fcntl
import os
from pathlib import Path
import stat
import subprocess
import sys

RELEASES = Path("/opt/clusterpilot-releases")
R4 = RELEASES / "20261213-r4"
R6 = RELEASES / "20261213-r6"
GATEWAY = RELEASES / "20261213-links4"
WEB = RELEASES / "20261213-web8"
CONTROLLER = RELEASES / "20261213-r7"
TOOL = CONTROLLER
if Path(__file__).resolve().parent == RELEASES / "20261213-r9":
    TOOL = GATEWAY = RELEASES / "20261213-r9"
    WEB = RELEASES / "20261213-web9"
if Path(__file__).resolve().parent == RELEASES / "20261214-r10":
    TOOL = GATEWAY = RELEASES / "20261214-r10"
    WEB = RELEASES / "20261214-web10"
if Path(__file__).resolve().parent == RELEASES / "20261214-r11":
    TOOL = GATEWAY = RELEASES / "20261214-r11"
    WEB = RELEASES / "20261214-web11"
if Path(__file__).resolve().parent == RELEASES / "20261214-r11-globe1":
    TOOL = GATEWAY = RELEASES / "20261214-r11-globe1"
    WEB = RELEASES / "20261214-web11-globe1"
if Path(__file__).resolve().parent == RELEASES / "20261222-r13-cognition1":
    TOOL = GATEWAY = RELEASES / "20261222-r13-cognition1"
    WEB = RELEASES / "20261222-web13-cognition1"
if Path(__file__).resolve().parent == RELEASES / "20261222-r14-devices":
    TOOL = GATEWAY = RELEASES / "20261222-r14-devices"
    WEB = RELEASES / "20261222-web14-devices"
if Path(__file__).resolve().parent == RELEASES / "20261222-r15-apricot":
    TOOL = GATEWAY = RELEASES / "20261222-r15-apricot"
    WEB = RELEASES / "20261222-web15-apricot"
if Path(__file__).resolve().parent == RELEASES / "20261222-r16-mist":
    TOOL = GATEWAY = RELEASES / "20261222-r16-mist"
    WEB = RELEASES / "20261222-web16-mist"
if Path(__file__).resolve().parent == RELEASES / "20261223-r17-spaces":
    TOOL = GATEWAY = RELEASES / "20261223-r17-spaces"
    WEB = RELEASES / "20261223-web17-spaces"
if Path(__file__).resolve().parent == RELEASES / "20261223-r18-spaces2":
    TOOL = GATEWAY = RELEASES / "20261223-r18-spaces2"
    WEB = RELEASES / "20261223-web18-spaces2"
if Path(__file__).resolve().parent == RELEASES / "20261223-r19-spaces3":
    TOOL = GATEWAY = RELEASES / "20261223-r19-spaces3"
    WEB = RELEASES / "20261223-web19-spaces3"
if Path(__file__).resolve().parent == RELEASES / "20261223-r20-services":
    TOOL = GATEWAY = RELEASES / "20261223-r20-services"
    WEB = RELEASES / "20261223-web20-services"
if Path(__file__).resolve().parent == RELEASES / "20261223-r21-inventory":
    TOOL = GATEWAY = RELEASES / "20261223-r21-inventory"
    WEB = RELEASES / "20261223-web21-inventory"
if Path(__file__).resolve().parent == RELEASES / "20261224-r22-groups":
    TOOL = GATEWAY = RELEASES / "20261224-r22-groups"
    WEB = RELEASES / "20261224-web22-groups"
if Path(__file__).resolve().parent == RELEASES / "20261224-r23-groups2":
    TOOL = GATEWAY = RELEASES / "20261224-r23-groups2"
    WEB = RELEASES / "20261224-web23-groups2"
if Path(__file__).resolve().parent == RELEASES / "20261224-r24-navigation":
    TOOL = GATEWAY = RELEASES / "20261224-r24-navigation"
    WEB = RELEASES / "20261224-web24-navigation"
if Path(__file__).resolve().parent == RELEASES / "20261224-r25-preview":
    TOOL = GATEWAY = RELEASES / "20261224-r25-preview"
    WEB = RELEASES / "20261224-web25-preview"
if Path(__file__).resolve().parent == RELEASES / "20261224-r26-catalog":
    TOOL = GATEWAY = RELEASES / "20261224-r26-catalog"
    WEB = RELEASES / "20261224-web26-catalog"
if Path(__file__).resolve().parent == RELEASES / "20261226-r27-paths":
    TOOL = GATEWAY = RELEASES / "20261226-r27-paths"
    WEB = RELEASES / "20261226-web27-paths"
if Path(__file__).resolve().parent == RELEASES / "20261229-r28-admin":
    TOOL = GATEWAY = RELEASES / "20261229-r28-admin"
    WEB = RELEASES / "20261229-web28-admin"
if Path(__file__).resolve().parent == RELEASES / "20270101-r29-profiles":
    TOOL = GATEWAY = RELEASES / "20270101-r29-profiles"
    WEB = RELEASES / "20270101-web29-profiles"
SITE = Path("/opt/clusterpilot-web")
OWNER = Path("/var/lib/clusterpilot-web/owner.json")
LEDGER = Path("/var/lib/clusterpilot-receipts/BC.sqlite3")


def require(ok):
    if not ok:
        raise ValueError("review current receipt deployment")


def trusted(directory):
    meta = directory.lstat()
    require(stat.S_ISDIR(meta.st_mode) and meta.st_uid == 0 and not meta.st_mode & 0o022
            and directory.resolve(strict=True) == directory)


def command(directory, *args):
    subprocess.run(args, cwd=directory, env={"PATH": "/usr/sbin:/usr/bin:/sbin:/bin", "LANG": "C"},
                   capture_output=True, timeout=50, check=True)


def check_files():
    for directory in (RELEASES, CONTROLLER, R4, R6, GATEWAY, WEB):
        trusted(directory)
    for path in (OWNER, LEDGER):
        meta = path.lstat()
        require(stat.S_ISREG(meta.st_mode) and meta.st_nlink == 1 and stat.S_IMODE(meta.st_mode) == 0o600)
    require(SITE.is_symlink() and SITE.resolve(strict=True) == WEB)
    for directory in (R4, R6, CONTROLLER, GATEWAY, WEB):
        command(directory, "sha256sum", "--strict", "--quiet", "-c", "SHA256SUMS")
    command(CONTROLLER, "/usr/bin/python3", "-B", "device_release.py", "A", "verify")
    command(GATEWAY, "/usr/bin/python3", "-B", "link_gateway.py", "verify")


def run(action):
    require(os.geteuid() == 0 and Path(__file__).resolve().parent == TOOL and sys.flags.isolated)
    os.umask(0o077)
    check_files()
    os.chdir(R4)
    sys.path.insert(0, str(R4))
    import continuity as c
    from check_owner import api, check_history
    from owner_view import publish
    from release import pi_paths

    require(c.get(c.CURRENT) == c.expected("A"))
    require(pi_paths()[0][0].read_bytes() == (R4 / "clusterpilot.ts").read_bytes())
    for path, data in c.changes("A").items():
        require(not path.is_symlink() and path.read_bytes() == data)
    command(R4, "systemctl", "is-active", *c.units("A"))
    if action == "publish":
        # Serialize export only, never take the caller or target audit lock.
        fd = os.open(CONTROLLER, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            require(SITE.resolve(strict=True) == WEB)
            publish()
        finally:
            os.close(fd)
    check_history(api("inventory"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("verify", "publish"))
    try:
        run(parser.parse_args().action)
    except (OSError, ValueError, RuntimeError, AssertionError, KeyError, subprocess.SubprocessError) as exc:
        raise SystemExit("receipt verification failed, review " + type(exc).__name__) from None
