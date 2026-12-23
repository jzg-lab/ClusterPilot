"""Install just the time-limited outbound reader on a verified A, B or C.

Use the dedicated administrator channel. No host credentials or raw service
lists are accepted. Stage returns a verifier for this node only.
"""
import argparse
import grp
import hashlib
import json
import os
import pwd
from pathlib import Path
import secrets
import stat
import subprocess
import sys
import time

BASE = Path("/opt/clusterpilot-releases/20261223-inventory21")
PRIVATE = BASE / "private"
ETC = Path("/etc/systemd/system")
MAIN = "clusterpilot-inventory.service"
TIMER = "clusterpilot-protect-inventory21"
SCANNER = "cp-scan21"
GROUP = "cp-inventory21"
CONTAINERS = "cp-containers21"


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def run(*args):
    return subprocess.run(args, text=True, capture_output=True, timeout=40, check=True).stdout.strip()


def safe(path, directory=False, mode=None):
    st = path.lstat()
    check(st.st_uid == 0 and not st.st_mode & 0o022 and
          (stat.S_ISDIR(st.st_mode) if directory else stat.S_ISREG(st.st_mode) and st.st_nlink == 1)
          and (mode is None or stat.S_IMODE(st.st_mode) == mode), "unexpected file or ownership")


def put(path, content, mode=0o600):
    with path.open("xb") as f:
        os.fchmod(f.fileno(), mode)
        f.write(content)
        f.flush()
        os.fsync(f.fileno())


def render(template, **params):
    text = (BASE / template).read_text().replace("@BASE@", str(BASE))
    for k, value in params.items():
        text = text.replace("@" + k + "@", value)
    return text.encode()


def scripts(docker):
    files, groups, sockets = {}, [], []
    for name, group in [("services", GROUP)] + ([("containers", CONTAINERS)] if docker else []):
        prefix = "clusterpilot-" + name
        socket = prefix + ".socket"
        groups.append(group)
        sockets.append(socket)
        files[socket] = render("summary.socket.in", NAME=name, GROUP=group)
        identity = "User=" + SCANNER
        privileged = name == "containers"
        files[prefix + "@.service"] = render(
            "summary@.service.in", NAME=name, IDENTITY="User=root" if privileged else identity,
            ACTION="--containers" if privileged else "--collect",
            HIDE="InaccessiblePaths=-/etc/clusterpilot -/var/lib/clusterpilot-web -/run/clusterpilot-web" +
                 (" -/run/docker.sock" if not privileged else ""))
    files[MAIN] = render("clusterpilot-inventory.service.in", SOCKETS=" ".join(sockets))
    return files, groups, sockets


def group_id(name):
    try:
        entry = grp.getgrnam(name)
    except KeyError:
        return None
    check(not entry.gr_mem, "unexpected group members")
    return entry.gr_gid


def scanner_id():
    try:
        user = pwd.getpwnam(SCANNER)
    except KeyError:
        return None
    check(user.pw_uid > 0 and user.pw_shell == "/usr/sbin/nologin"
          and user.pw_dir == "/nonexistent", "unexpected summary account")
    return user.pw_uid


def check_new(files, groups):
    check(scanner_id() is None, "existing summary account")
    try:
        pwd.getpwnam("cp-inventory")
        raise ValueError("existing publisher account")
    except KeyError:
        pass
    for f in files:
        check(not os.path.lexists(ETC / f) and not os.path.lexists(ETC / (f + ".d")), "existing unit")
        check(run("systemctl", "show", "-p", "LoadState", "--value", f.replace("@.service", "@check.service")) == "not-found", "existing service")
    for group in groups:
        check(group_id(group) is None, "unrelated group")
    for socket in ("clusterpilot-services", "clusterpilot-containers"):
        check(not os.path.lexists("/run/" + socket + ".sock"), "unexpected socket")


def current(node):
    safe(PRIVATE, True, 0o700)
    for f in ("agent.json", "scope.json"):
        safe(PRIVATE / f, mode=0o600)
    agent = json.loads((PRIVATE / "agent.json").read_bytes())
    profile = json.loads((PRIVATE / "scope.json").read_bytes())
    check(agent["node"] == node and profile == scope(node, agent["until"])
          and agent["profile"] == profile["profile"], "wrong scope")
    return agent


def scope(node, until):
    m = next(x for x in json.loads((BASE / "members.json").read_bytes()) if x["node"] == node)
    return dict(profile=m["profile"], sources=m["sources"], until=until, container_socket=node in "BC",
                registered_units={unit: "registered-" + str(id_) for unit, id_ in m["units"].items()})


def issue(node, until):
    check(int(time.time()) < until <= int(time.time()) + 7 * 86400, "check deadline")
    grant = scope(node, until)
    PRIVATE.mkdir(mode=0o700)
    put(PRIVATE / "scope.json", json.dumps(grant).encode())
    put(PRIVATE / "agent.json", json.dumps(dict(
        node=node, profile=grant["profile"], until=until, token=secrets.token_hex(32))).encode())


def restore(files, groups):
    # Only remove units and group IDs created by this installer.
    record = PRIVATE / "created.json"
    if not record.is_file():
        return
    safe(record, mode=0o600)
    created = json.loads(record.read_bytes())
    for unit, expected in files.items():
        path = ETC / unit
        if os.path.lexists(path):
            safe(path)
            check(path.read_bytes() == expected, "changed inventory unit")
    if (ETC / MAIN).exists():
        run("systemctl", "disable", "--now", MAIN)
    for unit in files:
        if unit.endswith(".socket") and (ETC / unit).exists():
            run("systemctl", "stop", unit)
    for unit in files:
        (ETC / unit).unlink(missing_ok=True)
    run("systemctl", "daemon-reload")
    if SCANNER in created and scanner_id() is not None:
        check(created[SCANNER] == scanner_id(), "summary account changed")
        run("userdel", SCANNER)
    for group in groups:
        if group in created and group_id(group) is not None:
            check(created[group] == group_id(group), "group identity changed")
            run("groupdel", group)
    record.unlink()


def deploy(node, files, groups):
    check_new(files, groups)
    run("systemd-run", "--quiet", "--collect", "--on-active=12m", "--timer-property=AccuracySec=1s",
        "--unit=" + TIMER, "/usr/bin/python3", "-IB", str(BASE / "install.py"), node, "rollback")
    run("systemctl", "is-active", TIMER + ".timer")
    record = PRIVATE / "created.json"
    check(not os.path.lexists(record), "check previous activation")
    created = {}
    put(record, b"{}")
    try:
        for group in groups:
            run("groupadd", "--system", group)
            created[group] = group_id(group)
            tmp = record.with_suffix(".partial")
            put(tmp, json.dumps(created).encode())
            tmp.replace(record)
        # D-Bus does not resolve transient UIDs on all supported systems.
        run("useradd", "--system", "--no-create-home", "--home-dir", "/nonexistent",
            "--shell", "/usr/sbin/nologin", "--gid", CONTAINERS if CONTAINERS in groups else "nogroup",
            SCANNER)
        created[SCANNER] = scanner_id()
        put(tmp, json.dumps(created).encode())
        tmp.replace(record)
        for unit, data in files.items():
            put(ETC / unit, data, 0o644)
        run("systemctl", "daemon-reload")
        run("systemctl", "enable", "--now", MAIN)
    except BaseException:
        restore(files, groups)
        raise


def verify(files, groups, sockets):
    for unit, expected in files.items():
        safe(ETC / unit, mode=0o644)
        check((ETC / unit).read_bytes() == expected, "inventory service mismatch")
    check(json.loads((PRIVATE / "created.json").read_bytes()) == {SCANNER: scanner_id(), **{g: group_id(g) for g in groups}},
          "group mismatch")
    run("systemctl", "is-enabled", MAIN)
    run("systemctl", "is-active", MAIN, *sockets)
    for unit in [MAIN, *sockets]:
        check(run("systemctl", "show", "-p", "ActiveState", "--value", unit) == "active" and
              not run("systemctl", "show", "-p", "DropInPaths", "--value", unit), "check units")
    pid = run("systemctl", "show", "-p", "MainPID", "--value", MAIN)
    check(Path("/proc", pid, "exe").resolve() == BASE / "clusterpilot-inventory", "agent binary")
    print("accepted", {name: int(run("systemctl", "show", "-p", "NAccepted", "--value", name))
                       for name in sockets})


def main(node, action, until):
    check(os.geteuid() == 0 and sys.flags.isolated and Path(__file__).resolve().parent == BASE, "wrong installer")
    for path in (BASE.parent, BASE):
        safe(path, True)
    os.chdir(BASE)
    os.umask(0o077)
    safe(BASE / "SHA256SUMS")
    run("sha256sum", "--strict", "--quiet", "-c", "SHA256SUMS")
    files, groups, sockets = scripts(node in "BC")
    if action == "rollback":
        restore(files, groups)
        return
    check(json.loads(Path("/opt/clusterpilot-standby/endpoints.json").read_bytes())["role"] == node,
          "wrong machine")
    if action == "stage":
        check_new(files, groups)
        if node in "BC":
            check(Path("/usr/bin/docker").is_file() and Path("/run/docker.sock").is_socket(), "list unavailable")
        if not PRIVATE.exists():
            issue(node, until)
        agent = current(node)
        check(agent["until"] == until and until > time.time(), "staged deadline differs")
        print(json.dumps(dict(node=node, until=until, digest=hashlib.sha256(agent["token"].encode()).hexdigest())))
        return
    agent = current(node)
    check(agent["until"] > time.time(), "enrollment expired")
    if action == "activate":
        deploy(node, files, groups)
    verify(files, groups, sockets)
    if action == "confirm":
        run("systemctl", "is-active", TIMER + ".timer")
        run("systemctl", "stop", TIMER + ".timer")
    print(node, action, "OK")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("node", choices=list("ABC"))
    parser.add_argument("action", choices=["stage","activate","verify","confirm","rollback"])
    parser.add_argument("--until", type=int, default=0)
    args = parser.parse_args()
    try:
        main(args.node, args.action, args.until)
    except (ValueError, OSError, subprocess.SubprocessError) as exc:
        reason = (str(exc) if isinstance(exc, ValueError) else
                  exc.cmd[0] + " returned " + str(exc.returncode) if isinstance(exc, subprocess.CalledProcessError)
                  else type(exc).__name__)
        raise SystemExit("inventory setup failed: " + reason) from None
