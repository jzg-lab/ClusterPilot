"""Enroll only this Mac's direct /32 on B or D, preserving fixed project origins.

Send the verified A/B/C/D inventory on stdin over a directly bound management
connection. Optional previous is the *known*, now unused physical /32. Use a
fresh private directory per change. Never infer a role from an IP difference.
"""
import argparse
from collections import Counter
import fcntl
from ipaddress import IPv4Address
import json
import os
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
if __name__ == "__main__" and sys.argv[1:2] == ["D"]:
    sys.path.insert(0, "/opt/clusterpilot-relay")

from release import arm, check, disarm, put
import standby_origin as d

PLAN = HERE / "physical-plan.json"
FILTER = Path("/etc/clusterpilot/overlay-filter.nft")
B_UNIT = "clusterpilot-easytier.service"
RULE = re.compile(r"tcp dport 11010 ip saddr != \{ ([\d., ]+) \} drop")
B_TEMPLATE = """table inet clusterpilot {
 chain input {
  type filter hook input priority 0; policy accept;
  tcp dport 11010 ip saddr != { FIXED } drop
  meta nfproto 10 tcp dport 11010 drop
  ip daddr 10.247.63.2 tcp dport 7411 iifname != "cp-et0" drop
  ip daddr 10.247.63.2 tcp dport 7411 ip saddr != 10.247.63.1 drop
 }
}"""


def b_members(raw, *, disk=False):
    body = " ".join(raw.split())
    if disk:
        prefix = "table inet clusterpilot { } flush table inet clusterpilot "
        check(body.startswith(prefix) and body.count("meta nfproto ipv4 tcp dport 11010") == 1,
              "unexpected project file")
        body = body[len(prefix):].replace("meta nfproto ipv4 tcp", "tcp")
    body = body.replace("meta nfproto ipv6 tcp", "meta nfproto 10 tcp")
    rows = RULE.findall(body)
    check(len(rows) == 1 and body == " ".join(B_TEMPLATE.split()).replace("FIXED", rows[0]),
          "review B project policy")
    ips = [d.address(v.strip()) for v in rows[0].split(",")]
    check(3 <= len(ips) == len(set(ips)) <= 4, "review B origin count")
    return sorted(ips)


def b_live():
    return b_members(d.run("nft", "-n", "list", "table", "inet", "clusterpilot"))


def b_disk():
    check(not FILTER.is_symlink() and FILTER.is_file() and FILTER.stat().st_uid == 0
          and FILTER.stat().st_gid == 0 and FILTER.stat().st_mode & 0o777 == 0o644, "review B policy file")
    return FILTER.read_text()


def b_apply(before, after, pid):
    left, right = b_members(before, disk=True), b_members(after, disk=True)
    check(b_disk() in (before, after) and b_live() in (left, right)
          and active("B") == pid, "concurrent B policy change")
    d.run("nft", "-c", "-f", "-", data=after.encode())
    if b_disk() != after:
        put(FILTER, after.encode(), 0o644)
    if b_live() != right:
        d.run("nft", "-f", "-", data=after.encode())
    check(b_live() == right and b_disk() == after and active("B") == pid, "review B update")


def active(role):
    unit = B_UNIT if role == "B" else d.relay.UNIT
    pid = d.run("systemctl", "show", unit, "-p", "MainPID", "--value")
    check(pid.isdecimal() and int(pid) > 1 and d.run("systemctl", "is-active", unit) == "active",
          "service not active")
    return pid


def sessions(role):
    if role == "D":
        return d.sessions()
    rows = d.run("ss", "-tnH", "state", "established", "( sport = :11010 )")
    return [d.address(row.split()[-1].rsplit(":", 1)[0].removeprefix("[::ffff:").rstrip("]"))
            for row in rows.splitlines()]


def validate(role, hosts, remote, local, clients, confirm=False):
    check(isinstance(hosts, dict) and set(hosts) in (set("ABCD"), set("ABCD") | {"previous"}),
          "expected the approved inventory")
    all_hosts = {d.address(hosts[k]) for k in "ABCD"}
    check(len(all_hosts) == 4 and d.address(remote) not in all_hosts, "independent direct source required")
    prior = hosts.get("previous")
    if "previous" in hosts:
        check(d.address(prior) not in all_hosts | {remote}, "unexpected prior source")
    check(role in ("B", "D") and (local == hosts[role] or
          (role == "B" and IPv4Address(local).is_private)), "wrong destination")
    fixed = {hosts[k] for k in "ABC"}
    # E shares A's origin on D. One additional original Mac session may
    # still exist through a registered server. No new sources by guesswork.
    counts = Counter(clients)
    required = Counter(hosts[k] for k in ("AC" if role == "B" else "AABC"))
    if confirm:
        required[remote] = 1
    check(not (required - counts) and set(counts - required) <= fixed
          and sum((counts - required).values()) <= (2 if role == "B" else 1),
          "review fixed and direct sessions")
    return sorted(fixed | ({prior} if prior else set())), sorted(fixed | {remote})


def verify(role, ips, pid):
    if role == "D":
        d.verify(ips, pid)
    else:
        check(b_live() == b_members(b_disk(), disk=True) == ips and active(role) == pid,
              "review B baseline")


def update(record, undo):
    role, old, new, pid = (record[k] for k in ("role", "old", "new", "pid"))
    if role == "D":
        d.apply(new if undo else old, old if undo else new, pid)
    else:
        a, b = record["before"], record["after"]
        check(b_members(a, disk=True) == old and b_members(b, disk=True) == new, "review B snapshot")
        b_apply(b if undo else a, a if undo else b, pid)


def main(role, action):
    check(os.geteuid() == 0 and HERE.stat().st_uid == 0 and not HERE.stat().st_mode & 0o077,
          "private administration directory required")
    if role == "D":
        d.relay.verify_path()
        subprocess.run(["sha256sum", "--strict", "--quiet", "-c", "SHA256SUMS"],
                       cwd=d.relay.BASE, capture_output=True, check=True, timeout=20)
    folder = d.relay.BASE if role == "D" else FILTER.parent
    fd = os.open(folder, os.O_RDONLY | os.O_DIRECTORY)
    fcntl.flock(fd, fcntl.LOCK_EX)
    timer = "physical-" + role
    pid = active(role)
    if action in ("plan", "activate"):
        check(not os.path.lexists(PLAN), "use a fresh directory")
        raw = sys.stdin.buffer.read(1025)
        check(len(raw) <= 1024, "unexpected inventory size")
        hosts = json.loads(raw)
        src, _, local, _ = os.environ["SSH_CONNECTION"].split()
        old, new = validate(role, hosts, src, local, sessions(role))
        verify(role, old, pid)
        record = dict(role=role, hosts=hosts, src=src, local=local, pid=pid, old=old, new=new)
        if role == "B":
            before = b_disk()
            after = RULE.sub(lambda m: m[0].replace(m[1], ", ".join(new)), before)
            check(b_members(after, disk=True) == new, "review B candidate")
            record.update(before=before, after=after)
            trial = after.encode()
        else:
            trial = d.transaction(new)
        d.run("nft", "-c", "-f", "-", data=trial)
        print(role, "pinned sources preserved, reviewed", len(old), "to", len(new))
        if action == "plan":
            return
        put(PLAN, json.dumps(record).encode(), 0o600)
        arm(timer, Path(__file__).resolve(), role)
        try:
            update(record, False)
        except Exception:
            update(record, True)
            raise
        print(role, "direct source staged, rollback armed")
        return
    check(PLAN.is_file() and not PLAN.is_symlink() and PLAN.stat().st_uid == 0
          and not PLAN.stat().st_mode & 0o077, "check local plan")
    record = json.loads(PLAN.read_bytes())
    check(record["role"] == role and record["pid"] == pid, "review change owner")
    if action == "rollback":
        update(record, True)
        print(role, "restored")
        return
    verify(role, record["new"], pid)
    src, _, local, _ = os.environ["SSH_CONNECTION"].split()
    check(src == record["src"] and local == record["local"], "management path changed")
    validate(role, record["hosts"], src, local, sessions(role), confirm=True)
    print(role, "verified direct and fixed sessions, same process")
    if action == "confirm":
        disarm(timer)


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("role", choices=["B", "D"])
    parser.add_argument("action", choices=["plan", "activate", "verify", "confirm", "rollback"])
    opts = parser.parse_args()
    try:
        main(opts.role, opts.action)
    except (OSError, KeyError, ValueError, TypeError, subprocess.SubprocessError) as exc:
        raise SystemExit("check failed: " + type(exc).__name__) from None
