"""Maintain only the roaming Mac origin on the existing D relay.

Run in a fresh private directory over the affected Mac's direct management
connection. Read the previous role-to-address mapping on stdin, never from a
public IP service or a guessed difference. No unit restart or global rule flush.
"""

import argparse
from collections import Counter
from contextlib import contextmanager
import fcntl
from ipaddress import IPv4Address
import json
import os
from pathlib import Path
import re
import subprocess
import sys

if __name__ == "__main__":
    # Reuse the exact unit and filter templates of the verified deployment.
    sys.path.insert(0, "/opt/clusterpilot-relay")

from release import arm, check, disarm, put
import standby_relay as relay

HERE = Path(__file__).resolve().parent
PLAN = HERE / "rotation.json"
TIMER = "standby-origin"
RUNTIME = Path("/run/systemd/system.control") / (relay.UNIT + ".d") / "50-IPAddressAllow.conf"
REFRESH = HERE / "refresh-pending.json"
SERVER = ("A", "B", "C")
SOURCE_SET = re.compile(r"ip saddr != \{ ([\d., ]+) \} drop")


def address(text):
    check(isinstance(text, str), "expected one IPv4 address")
    try:
        ip = IPv4Address(text)
    except ValueError:
        raise RuntimeError("invalid IPv4 address") from None
    check(str(ip) == text and ip.is_global and not ip.is_multicast, "public unicast address required")
    return str(ip)


def addresses(mapping):
    check(isinstance(mapping, dict) and set(mapping) == {*SERVER, "Mac"}, "four role names required")
    unique = {address(mapping[key]) for key in SERVER}
    check(len(unique) == 3, "review the fixed origins")
    return sorted(unique | {address(mapping["Mac"])})


def rotation(before, remote, local, clients):
    old = addresses(before)
    after = dict(before, Mac=address(remote))
    new = addresses(after)
    check(address(local) not in set(old + new), "relay must be independent")
    check(old != new, "no address set change")
    # If the old Mac shared an address, keep the fixed role at that address.
    # Never derive fixed roles from the number of different active addresses.
    check(Counter(clients) == Counter(before[k] for k in SERVER), "verify three fixed sessions first")
    return after


def live_template(text):
    text = " ".join(text.split()).replace("meta nfproto 10 drop", "meta nfproto ipv6 drop")
    rows = SOURCE_SET.findall(text)
    check(len(rows) == 1, "review live relay source rule")
    values = [address(x.strip()) for x in rows[0].split(",")]
    check(len(set(values)) == len(values) in (3, 4), "unexpected number of relay sources")
    ordered = sorted(values)
    expected = " ".join(relay.filter_text(ordered).decode().split())
    normalized = SOURCE_SET.sub(lambda match: match[0].replace(match[1], ", ".join(ordered)), text)
    check(normalized == expected, "unexpected live relay policy")
    return ordered


def run(*args, data=None):
    result = subprocess.run(args, input=data, timeout=15, capture_output=True)
    check(result.returncode == 0, "failed " + args[0] + " check on D")
    return result.stdout.decode().strip()


def field(key):
    return run("systemctl", "show", relay.UNIT, "-p", key, "--value")


def sessions():
    rows = run("ss", "-tnH", "state", "established", f"( sport = :{relay.PORT} )")
    return [
        address(row.split()[-1].rsplit(":", 1)[0].removeprefix("[::ffff:").rstrip("]"))
        for row in rows.splitlines()
    ]


def live():
    return live_template(run("nft", "-n", "list", "table", "inet", relay.RULE))


def files(ips):
    return {
        relay.SERVICE: (relay.unit(ips), 0o644),
        relay.BASE / relay.UNIT: (relay.unit(ips), 0o644),
        relay.LIMIT: (relay.filter_text(ips), 0o600),
    }


def validate_files(a, b):
    left, right = files(a), files(b)
    for path, (content, mode) in left.items():
        check(
            path.is_file()
            and not path.is_symlink()
            and path.stat().st_uid == 0
            and (path.stat().st_mode & 0o777) == mode
            and path.read_bytes() in (content, right[path][0]),
            "review existing relay files",
        )


def verify(ips, pid):
    validate_files(ips, ips)
    check(live() == ips and field("NeedDaemonReload") == "no" and not field("DropInPaths"), "relay drift")
    expected = {ip + "/32" for ip in ["127.0.0.1", *ips]}
    check(set(field("IPAddressAllow").split()) == expected, "review relay service addresses")
    check(set(field("IPAddressDeny").split()) == {"0.0.0.0/0", "::/0"}, "review relay service restrictions")
    check(pid.isdecimal() and int(pid) > 1 and field("MainPID") == pid, "relay process changed")
    relay.verify()


def transaction(ips):
    return f"delete table inet {relay.RULE}\n".encode() + relay.filter_text(ips)


def refresh_allowed(ips, pid):
    # systemd 257 can show the new file values while its running service still
    # filters the new source. Reapply exactly this verified set to the cgroup.
    # Do not stop EasyTier, remove a preexisting drop-in, or reset deny rules.
    path = RUNTIME
    full = {"127.0.0.1", *ips}
    allowed = {ip + "/32" for ip in full}
    check(not os.path.lexists(path) and not field("DropInPaths")
          and field("MainPID") == pid and set(field("IPAddressAllow").split()) == allowed
          and set(field("IPAddressDeny").split()) == {"0.0.0.0/0", "::/0"}, "review runtime restrictions")
    check(not os.path.lexists(REFRESH), "unfinished address refresh")
    put(REFRESH, json.dumps(dict(ips=ips, pid=pid)).encode(), 0o600)
    run("systemctl", "set-property", "--runtime", relay.UNIT, "IPAddressAllow=" + " ".join(sorted(full)))
    finish_refresh(ips, pid)


def finish_refresh(ips, pid):
    path = RUNTIME
    full = {"127.0.0.1", *ips}
    allowed = {ip + "/32" for ip in full}
    check(field("DropInPaths") in ("", str(path)) and field("MainPID") == pid
          and set(field("IPAddressDeny").split()) == {"0.0.0.0/0", "::/0"}, "review partial service change")
    check(path.is_file() and not path.is_symlink() and path.stat().st_uid == 0, "missing runtime property")
    rows = [s.strip() for s in path.read_text().splitlines() if s.strip() and not s.lstrip().startswith("#")]
    check(rows and rows[0] == "[Service]" and all(s.startswith("IPAddressAllow=") for s in rows[1:]),
          "review generated service file")
    values = {v.removesuffix("/32") for row in rows[1:] for v in row.partition("=")[2].split()}
    check(values == full and set(field("IPAddressAllow").split()) == allowed
          and field("MainPID") == pid, "review generated address set")
    path.unlink()
    run("systemctl", "daemon-reload")
    REFRESH.unlink()


def recover_refresh(old, wanted, pid):
    # The timer may fire after systemctl created our transient file but before
    # the caller could remove it. Require our own marker AND exact generated
    # property before removal. An unrelated drop-in always blocks recovery.
    if not os.path.lexists(REFRESH):
        return
    check(REFRESH.is_file() and not REFRESH.is_symlink() and REFRESH.stat().st_uid == 0
          and REFRESH.stat().st_mode & 0o077 == 0, "untrusted refresh record")
    marker = json.loads(REFRESH.read_bytes())
    check(marker in (dict(ips=old, pid=pid), dict(ips=wanted, pid=pid))
          and live() == marker["ips"] and field("MainPID") == pid, "review interrupted refresh")
    if os.path.lexists(RUNTIME):
        finish_refresh(marker["ips"], pid)
    else:
        check(field("DropInPaths") in ("", str(RUNTIME)), "review additional service properties")
        run("systemctl", "daemon-reload")
        check(not field("DropInPaths") and field("MainPID") == pid, "review reloaded relay")
        REFRESH.unlink()


def apply(old, wanted, pid):
    # Each individual file may be on either side after an interrupted write.
    # If anything unrelated has changed, leave it intact for operator review.
    validate_files(old, wanted)
    recover_refresh(old, wanted, pid)
    check(
        live() in (old, wanted) and not field("DropInPaths") and field("MainPID") == pid,
        "review partial update",
    )
    run("nft", "-c", "-f", "-", data=transaction(wanted))
    for path, (content, mode) in files(wanted).items():
        if path.read_bytes() != content:
            put(path, content, mode)
    run("systemctl", "daemon-reload")
    current = live()
    check(current in (old, wanted) and field("MainPID") == pid, "relay changed during update")
    if current != wanted:
        run("nft", "-f", "-", data=transaction(wanted))
    verify(wanted, pid)
    refresh_allowed(wanted, pid)
    verify(wanted, pid)


def main(action):
    relay.verify_path()
    subprocess.run(["sha256sum", "--quiet", "-c", "SHA256SUMS"], cwd=relay.BASE, check=True, timeout=20)
    pid = field("MainPID")
    if action == "inspect":
        ips = live()
        verify(ips, pid)
        clients = sessions()
        print("origins", len(ips), "sessions", len(clients), "distinct", len(set(clients)))
        return
    check(
        HERE != relay.BASE and HERE.stat().st_uid == 0 and not HERE.stat().st_mode & 0o077,
        "fresh private directory required",
    )
    # Serialize manual confirmation and local recovery on the same host.
    with lock_directory() as locked:
        fcntl.flock(locked, fcntl.LOCK_EX)
        if action in ("activate", "plan"):
            check(not PLAN.exists() and not PLAN.is_symlink(), "use a fresh directory per change")
            raw = sys.stdin.buffer.read(1025)
            check(len(raw) <= 1024, "unexpected map size")
            before = json.loads(raw)
            old = addresses(before)
            verify(old, pid)
            remote, _, local, _ = os.environ["SSH_CONNECTION"].split()
            after = rotation(before, remote, local, sessions())
            wanted = addresses(after)
            run("nft", "-c", "-f", "-", data=transaction(wanted))
            print("fixed origins preserved", len(old), "to", len(wanted))
            if action == "plan":
                return
            put(PLAN, json.dumps(dict(before=before, after=after, pid=pid)).encode(), 0o600)
            arm(TIMER, Path(__file__).resolve())
            try:
                apply(old, wanted, pid)
            except Exception:
                apply(wanted, old, pid)
                raise
            return
        check(
            PLAN.is_file()
            and not PLAN.is_symlink()
            and PLAN.stat().st_uid == 0
            and not PLAN.stat().st_mode & 0o077,
            "unexpected rotation record",
        )
        record = json.loads(PLAN.read_bytes())
        before, after = record["before"], record["after"]
        old, wanted = addresses(before), addresses(after)
        check(all(before[k] == after[k] for k in SERVER) and pid == record["pid"], "review fixed origins")
        if action == "rollback":
            apply(wanted, old, pid)
            print("prior relay origins restored")
        else:
            verify(wanted, pid)
            check(Counter(sessions()) == Counter(after.values()), "confirm the four sessions first")
            disarm(TIMER)


@contextmanager
def lock_directory():
    fd = os.open(relay.BASE, os.O_RDONLY | os.O_DIRECTORY)
    try:
        yield fd
    finally:
        os.close(fd)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("inspect", "plan", "activate", "confirm", "rollback"))
    os.umask(0o077)
    main(parser.parse_args().action)
