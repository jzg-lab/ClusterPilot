"""Upgrade one existing ClusterPilot Linux member's client return path.

Only replies on established local TCP sessions within the member subnet.
Leave the service ACLs, unrequested inbound traffic and forwarding unchanged.
Use the same protected release convention as filter.py.
"""
import argparse
import fcntl
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import subprocess

from release import BASE, arm, check, cmd, disarm, put

RULES = Path("/etc/clusterpilot-member/filter.nft")
OLD = BASE / "reply.before"
NEW = BASE / "reply.after"
NAME = "member-reply"
DROP = '  iifname "cp-et0" drop\n'


def change(before, address):
    private = ipaddress.IPv4Interface(address)
    check(private.network.is_private and not private.ip.is_loopback and not private.ip.is_link_local
          and not private.ip.is_reserved and not private.ip.is_unspecified and private.network.prefixlen >= 16,
          "expected a private member subnet")
    text = before.decode("ascii")
    check(text.startswith("table inet clusterpilot_member {}\nflush table inet clusterpilot_member\n"
                          "table inet clusterpilot_member {\n chain input {\n")
          and text.count(DROP) == 2 and text.index(DROP) < text.index(" chain forward {")
          and f"ip daddr {private.ip} tcp dport {{ 22, 7411 }} accept" in text
          and "ct direction" not in text and "ct state" not in text, "unexpected existing member filter")
    rule = (f'  iifname "cp-et0" ip saddr {private.network} ip daddr {private.ip} '
            'meta l4proto tcp ct direction reply ct state established accept\n')
    return text.replace(DROP, rule + DROP, 1).encode("ascii")


def captured(*args, data=None):
    return subprocess.run(args, input=data, capture_output=True, timeout=20, check=True).stdout


def rendered(raw):
    # Get the canonical representation in a fresh, disconnected network
    # namespace. No changes are made to the running host during staging.
    return captured("unshare", "--net", "--", "/bin/sh", "-ec",
                    "nft -f - && nft list table inet clusterpilot_member", data=raw)


def active():
    return captured("nft", "list", "table", "inet", "clusterpilot_member")


def local_address():
    info = json.loads(captured("ip", "-j", "-4", "addr", "show", "dev", "cp-et0"))
    rows = [x for i in info for x in i["addr_info"] if x["scope"] == "global"]
    check(len(rows) == 1, "expected one assigned member address")
    return str(ipaddress.IPv4Interface(f'{rows[0]["local"]}/{rows[0]["prefixlen"]}'))


def private(path):
    m = path.lstat()
    check(path.resolve(strict=True) == path and path.is_file() and m.st_uid == 0 and
          m.st_nlink == 1 and m.st_mode & 0o777 == 0o600 and m.st_size < 8192, "check member policy")
    return path.read_bytes()


def validate(raw):
    captured("nft", "-c", "-f", "-", data=raw)
    return rendered(raw)


def install(raw, allowed):
    check(private(RULES) in allowed and active() in [rendered(v) for v in allowed],
          "member configuration changed outside this release")
    target = validate(raw)
    put(RULES, raw, 0o600, RULES.stat().st_gid)
    fd = os.open(RULES.parent, os.O_DIRECTORY | os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)
    captured("nft", "-f", "-", data=raw)
    check(private(RULES) == raw and active() == target, "member reply policy not applied")


def execute(action):
    if action == "prepare":
        before = private(RULES)
        after = change(before, local_address())
        check(not os.path.lexists(OLD) and not os.path.lexists(NEW), "use a new release directory")
        check(active() == validate(before) and validate(after) != active(), "review active member policy")
        put(OLD, before, 0o600)
        put(NEW, after, 0o600)
        return
    old, new = private(OLD), private(NEW)
    if action == "rollback":
        # Restoration works with the overlay stopped, including after losing
        # the remote management session.
        install(old, (old, new))
        return
    check(new == change(old, local_address()), "policy or member address changed")
    if action == "activate":
        check(private(RULES) == old and active() == rendered(old), "member already updated")
        arm(NAME, Path(__file__).resolve())
        try:
            install(new, (old,))
        except BaseException:
            install(old, (old, new))
            raise
    check(private(RULES) == new and active() == rendered(new), "unconfirmed member policy")
    cmd("systemctl", "is-active", "clusterpilot-member-mesh", "clusterpilot-member-node")
    if action == "confirm":
        disarm(NAME)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("prepare", "activate", "confirm", "verify", "rollback"))
    action = parser.parse_args().action
    check(os.geteuid() == 0 and BASE.parent == Path("/opt/clusterpilot-releases") and
          BASE.stat().st_uid == 0 and not BASE.stat().st_mode & 0o022, "unexpected release")
    with (BASE / ".reply.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        execute(action)
    print("member reply policy", action, "OK", hashlib.sha256(private(RULES)).hexdigest()[:12])
