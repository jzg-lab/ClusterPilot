"""Narrow B -> C HTTPS exception in the project's own C table. Does not restart the mesh."""
import argparse
import hashlib
from pathlib import Path
from release import BASE, arm, check, cmd, disarm, put

RULES = Path("/etc/clusterpilot-member/filter.nft")
BACKUP = BASE / "filter.before"
CANDIDATE = BASE / "filter.after"
NAME = "c-peer-filter"


def change(before, source, target):
    import ipaddress
    origin, dest = map(ipaddress.IPv4Address, (source, target))
    check(origin != dest and origin.is_private and dest.is_private, "private peer addresses required")
    mark = b'  iifname "cp-et0" drop\n'
    check(before.count(mark) == 2 and before.count(b'chain input {') == 1, "unexpected project filter")
    rule = f'  iifname "cp-et0" ip saddr {origin} ip daddr {dest} tcp dport 7411 accept\n'.encode()
    check(rule not in before, "rule already exists")
    return before.replace(mark, rule + mark, 1)


def apply(source):
    mode = RULES.stat().st_mode & 0o777
    put(RULES, source.read_bytes(), mode, RULES.stat().st_gid)
    cmd("nft", "-f", RULES)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=("prepare", "activate", "confirm", "rollback"))
    parser.add_argument("--source")
    parser.add_argument("--target")
    parser.add_argument("--expected")
    options = parser.parse_args()
    current = RULES.read_bytes()
    if options.action == "prepare":
        check(not BACKUP.exists(), "already prepared")
        check(hashlib.sha256(current).hexdigest() == options.expected, "filter changed since review")
        after = change(current, options.source, options.target)
        put(BACKUP, current, 0o600)
        put(CANDIDATE, after, 0o600)
        cmd("nft", "-c", "-f", CANDIDATE)
    elif options.action == "activate":
        check(BACKUP.read_bytes() == current, "filter changed")
        cmd("nft", "-c", "-f", CANDIDATE)
        arm(NAME, Path(__file__).resolve())
        try:
            apply(CANDIDATE)
        except Exception:
            apply(BACKUP)
            raise
    elif options.action == "confirm":
        check(CANDIDATE.read_bytes() == current, "unexpected policy")
        disarm(NAME)
    else:
        check(current in (BACKUP.read_bytes(), CANDIDATE.read_bytes()), "external change, review required")
        apply(BACKUP)


if __name__ == "__main__":
    main()
