"""On the designated B, replace only the single Mac origin for the project listener.

Use from the affected Mac's direct authenticated management connection. Require
A and C to be the two confirmed direct peers. Leave other tables untouched.
"""
import argparse
from ipaddress import IPv4Address
import os
from pathlib import Path
import re
import subprocess
from release import BASE, arm, check, cmd, disarm, put

FILE = Path("/etc/clusterpilot/overlay-filter.nft")
BEFORE, AFTER = BASE / "origin.before", BASE / "origin.after"
TIMER = "mac-origin"
SELECTOR = re.compile(r"tcp dport 11010 ip saddr != \{ ([0-9., ]+) \} drop")


def output(*args):
    return subprocess.check_output(args, timeout=10, text=True)


def members(data):
    matches = SELECTOR.findall(data)
    check(len(matches) == 1, "review project's listener rule")
    hosts = [str(IPv4Address(item.strip())) for item in matches[0].split(",")]
    check(len(set(hosts)) == len(hosts) == 3, "review existing project origins")
    return hosts


def candidate(data, active, new):
    hosts = members(data)
    check(len(active) == 2 and active < set(hosts), "expected exactly A and C")
    check(new not in hosts and IPv4Address(new).is_global, "expected new public Mac origin")
    old, = set(hosts)-active
    return SELECTOR.sub(lambda m: m.group().replace(m[1], ", ".join(new if h == old else h for h in hosts)), data)


def peers():
    listing = output("/opt/clusterpilot/bin/easytier-cli", "-p", "127.0.0.1:15888", "peer")
    return {match for line in listing.splitlines() if "p2p" in line
            for match in re.findall(r"\b10\.247\.63\.\d+\b", line)}


def live():
    return set(members(output("nft", "list", "table", "inet", "clusterpilot")))


def apply(before, after):
    check(FILE.read_bytes() == before.read_bytes() and live() == set(members(before.read_text())),
          "project policy changed")
    cmd("nft", "-c", "-f", after)
    cmd("nft", "-f", after)
    try:
        put(FILE, after.read_bytes(), FILE.stat().st_mode & 0o777, FILE.stat().st_gid)
    except Exception:
        cmd("nft", "-f", before)
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("activate", "confirm", "rollback"))
    options = parser.parse_args()
    check(os.geteuid() == 0 and BASE.stat().st_uid == 0 and not BASE.stat().st_mode & 0o077,
          "private administrative folder required")
    ac = {"10.247.63.1", "10.247.63.3"}
    if options.action == "activate":
        check(not BEFORE.exists() and not AFTER.exists(), "use a fresh directory")
        check(peers() == ac, "review active members")
        clients = output("ss", "-tnH", "state", "established", "( sport = :11010 )").splitlines()
        active = {line.split()[-1].rsplit(":",1)[0].removeprefix("[::ffff:").rstrip("]") for line in clients}
        new = str(IPv4Address(os.environ["SSH_CONNECTION"].split()[0]))
        before = FILE.read_text()
        check(before.count("table inet clusterpilot") == 3 and before.count("table ") == 3
              and "flush ruleset" not in before and before.count("dport 11010") == 2,
              "review project filter structure")
        put(BEFORE, before.encode(), 0o600)
        put(AFTER, candidate(before, active, new).encode(), 0o600)
        cmd("nft", "-c", "-f", AFTER)
        arm(TIMER, Path(__file__).resolve())
        apply(BEFORE, AFTER)
    elif options.action == "confirm":
        check(peers() == ac | {"10.247.63.10"} and FILE.read_bytes() == AFTER.read_bytes()
              and live() == set(members(AFTER.read_text())), "not all peers returned")
        disarm(TIMER)
    elif FILE.read_bytes() != BEFORE.read_bytes():
        apply(AFTER, BEFORE)


if __name__ == "__main__":
    main()
