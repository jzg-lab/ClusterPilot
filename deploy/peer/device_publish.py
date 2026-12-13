"""A-only, unprivileged device renewal. The controller reads the public feed only."""
import fcntl
import json
import os
from pathlib import Path
import pwd
import stat
import subprocess
import sys
import tempfile

BASE = Path(__file__).resolve().parent
SIGNER = "cp-device-signer"
ROOT = Path("/var/lib/clusterpilot-device-authority")
FEED = Path("/var/lib/clusterpilot-device-feed")
ROSTER = "current.signed"


def require(condition):
    if not condition:
        raise ValueError("review signer or public feed")


def public_bytes(authority, status):
    src = authority / ROSTER
    info = src.lstat()
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_uid == os.geteuid()
            and info.st_size <= 65536 and not info.st_mode & 0o077)
    data = src.read_bytes()
    signed = json.loads(data)
    require(set(signed) == {"body", "signature"} and set(signed["body"]) == {"roster", "retired", "since"})
    roster = signed["body"]["roster"]
    require(set(roster) == {"network", "version", "issued_unix", "expires_unix", "devices", "routes"}
            and all(set(m) == {"id", "public", "expires_unix"} for m in roster["devices"])
            and all(set(r) == {"source", "target", "service"} for r in roster["routes"])
            and status["stage"] == "verified" and status["version"] == roster["version"]
            and status["expires_unix"] == roster["expires_unix"])
    return data


def renew(root, feed, binary, group, retirement=()):
    # Serialize the *whole* operation. An old timer invocation must never
    # overwrite the exported decision after a concurrent retirement.
    fd = os.open(root, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        authority = root / "authority"
        cmd = "retire" if retirement else "renew"
        result = subprocess.run([binary, cmd, authority, *retirement], check=True, timeout=10,
                                stdin=subprocess.DEVNULL, capture_output=True)
        status = json.loads(result.stdout)
        data = public_bytes(authority, status)
        path = feed / ROSTER
        if path.exists() or path.is_symlink():
            s = path.lstat()
            require(stat.S_ISREG(s.st_mode) and s.st_nlink == 1 and s.st_uid == os.geteuid()
                    and s.st_gid == group and stat.S_IMODE(s.st_mode) == 0o640 and s.st_size <= 65536)
            if path.read_bytes() == data:
                return status
        raw, name = tempfile.mkstemp(dir=feed)
        try:
            with os.fdopen(raw, "wb") as out:
                require(os.fstat(raw).st_gid == group)
                out.write(data)
                out.flush()
                os.fchmod(raw, 0o640)
                os.fsync(raw)
            os.replace(name, path)
            handle = os.open(feed, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
            try:
                os.fsync(handle)
            finally:
                os.close(handle)
        finally:
            Path(name).unlink(missing_ok=True)
        return status
    finally:
        os.close(fd)


def main(args):
    os.umask(0o077)
    uid = pwd.getpwnam(SIGNER).pw_uid
    gid = pwd.getpwnam("cp-controller").pw_gid
    require(uid == os.geteuid() and uid != 0 and sys.flags.isolated)
    for folder, mode in [(ROOT, 0o700), (FEED, 0o2750)]:
        meta = folder.lstat()
        require(folder.resolve(strict=True) == folder and stat.S_ISDIR(meta.st_mode)
                and meta.st_uid == uid and stat.S_IMODE(meta.st_mode) == mode)
    require(FEED.stat().st_gid == gid)
    require(not args or (len(args) == 3 and args[0] == "retire" and args[1] in ("B", "C")
                         and args[2].isdecimal() and 0 < int(args[2]) < 2**64))
    status = renew(ROOT, FEED, BASE / "clusterpilot-device", gid, args[1:])
    print("verified device roster", status["version"], "valid until", status["expires_unix"],
          "members", status["devices"], "routes", status["routes"])


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        raise SystemExit("device feed update failed: " + type(error).__name__) from None
