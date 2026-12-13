"""Read-only check of the two provisioned contacts on a registered member.

Use the member's local management channel. Print only counts and times.
A stable observation window is not an exit permit or a business receipt.
"""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import subprocess
import sys
import time


def measure(role, read, samples, interval, clock=time.monotonic, pause=time.sleep):
    started = clock()
    counters = Counter()
    changes = []
    previous = None
    max_gap = 0
    last = started
    for i in range(samples):
        wait = started + interval * i - clock()
        if wait > 0:
            pause(wait)
        try:
            state = read()
            via_b = role == "B" or state["original_up"] == 1 or (
                role == "Mac" and state["physical_B"] is True)
            via_d = state["transport_up"] is True or (role == "Mac" and state["physical_D"] is True)
            if not state["configured"]:
                issue = "missing"
            elif not via_d:
                issue = "disconnected"
            elif state["relay_seen"] is not True:
                issue = "unconfirmed"
            else:
                issue = "observed"
        except (KeyError, ValueError, OSError, RuntimeError, subprocess.SubprocessError):
            via_b, issue = None, "unknown"
        now = clock()
        max_gap = max(max_gap, now - last)
        last = now
        current = (via_b, issue)
        counters[issue] += 1
        if via_b is True:
            counters["primaryObserved"] += 1
        if previous != current:
            changes.append(dict(offsetMs=round(1000 * (now - started)), B=via_b, D=issue))
            previous = current
    return dict(node=role, samples=samples, intervalSec=interval, elapsedMs=round(1000 * (last - started)),
                maxGapMs=round(max_gap * 1000), counts=dict(counters), transitions=changes,
                continuous=(counters["observed"] == samples and counters["primaryObserved"] == samples
                            and max_gap <= interval * 2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("node", choices=["A", "B", "C", "Mac"])
    parser.add_argument("--samples", type=int, default=37)
    parser.add_argument("--interval", type=int, default=5)
    args = parser.parse_args()
    if not 3 <= args.samples <= 121 or not 2 <= args.interval <= 30:
        parser.error("choose 3–121 samples, 2–30 seconds apart")
    root = (Path.home() / "Library/Application Support/ClusterPilotNode/standby"
            if args.node == "Mac" else Path("/opt/clusterpilot-standby"))
    if (not sys.flags.isolated or root.resolve() != root or root.stat().st_uid != os.getuid()
            or root.stat().st_mode & 0o077 or (args.node == "Mac") != (sys.platform == "darwin")
            or (args.node != "Mac" and os.getuid() != 0)):
        raise RuntimeError("use the enrolled member account and python3 -IB")
    sys.path.insert(0, str(root))
    from standby_peer import FILE, expected, report
    bindings = expected(args.node, json.loads(FILE.read_bytes()))
    result = measure(args.node, lambda: report(args.node, *bindings), args.samples, args.interval)
    print(json.dumps(result, separators=(",", ":")), flush=True)
    return 0 if result["continuous"] else 2


if __name__ == "__main__":
    sys.exit(main())
