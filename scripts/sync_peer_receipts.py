"""Reconcile the approved B/observer -> C reads over existing authenticated management channels.

No new read or service operation. Missing records stay pending. On a partial
failure the other authenticated stream still reaches A. Re-running is safe.
"""
import argparse
from collections import Counter
import hashlib
import io
import json
from pathlib import Path
import re
import subprocess
import sys

from peer_report import extract

BASE = "/opt/clusterpilot-releases/20261213-r4"
CURRENT = "/opt/clusterpilot-releases/20261214-r11"
LEDGER = "/var/lib/clusterpilot-receipts/BC.sqlite3"
AUDIT = {"B": ("source", "/var/lib/clusterpilot-peer/audit.jsonl"),
         "C": ("target", "/var/lib/clusterpilot-member-node/audit.jsonl")}
MAX_BYTES = 16 * 1024 * 1024


def checked_command(args):
    digest = hashlib.sha256(Path(__file__).with_name("peer_report.py").read_bytes()).hexdigest()
    return (f"set -eu; cd {BASE}; test \"$(sha256sum peer_report.py | cut -d' ' -f1)\" = {digest}; "
            f"exec python3 -IB peer_report.py B C {args}")


def transfer(call, node):
    role, audit = AUDIT[node]
    raw = call(node, checked_command(f"{audit} --role {role}"), b"")
    if len(raw) > MAX_BYTES:
        raise ValueError("review export size")
    # Re-encode the allowlist. Extra input fields must not reach the ledger.
    rows = list(extract(io.BytesIO(raw), "B", "C", role, True))
    if len(rows) != len(raw.splitlines()) or any(r["agent"] != "observer" for r in rows):
        raise ValueError("different principal or unexpected export")
    payload = b"".join(json.dumps(r, separators=(",", ":"), sort_keys=True).encode() + b"\n" for r in rows)
    call("A", checked_command(f"- --role {role} --ledger {LEDGER}"), payload)
    return len(rows)


def sync(call, nodes=("B", "C"), publish=True):
    counts, failed = {}, []
    for node in nodes:
        try:
            counts[node] = transfer(call, node)
        except (ValueError, KeyError, TypeError, OSError, RuntimeError, subprocess.SubprocessError):
            failed.append(node)
    if not counts:
        raise RuntimeError("no verified exports available")
    status = call("A", checked_command(f"--ledger {LEDGER}"), b"")
    rows = [json.loads(ln) for ln in status.splitlines()]
    if len({r["request_id"] for r in rows}) != len(rows):
        raise ValueError("duplicate result")
    if publish:
        call("A", "set -eu; case $(readlink -f /opt/clusterpilot-web) in "
             "/opt/clusterpilot-releases/20261222-web13-cognition1) cd /opt/clusterpilot-releases/20261222-r13-cognition1 ;; "
             "/opt/clusterpilot-releases/20261222-web14-devices) cd /opt/clusterpilot-releases/20261222-r14-devices ;; "
             "/opt/clusterpilot-releases/20261222-web15-apricot) cd /opt/clusterpilot-releases/20261222-r15-apricot ;; "
             "/opt/clusterpilot-releases/20261222-web16-mist) cd /opt/clusterpilot-releases/20261222-r16-mist ;; "
             "/opt/clusterpilot-releases/20261223-web17-spaces) cd /opt/clusterpilot-releases/20261223-r17-spaces ;; "
             "/opt/clusterpilot-releases/20261223-web18-spaces2) cd /opt/clusterpilot-releases/20261223-r18-spaces2 ;; "
             "/opt/clusterpilot-releases/20261223-web19-spaces3) cd /opt/clusterpilot-releases/20261223-r19-spaces3 ;; "
             "/opt/clusterpilot-releases/20261223-web20-services) cd /opt/clusterpilot-releases/20261223-r20-services ;; "
             "/opt/clusterpilot-releases/20261223-web21-inventory) cd /opt/clusterpilot-releases/20261223-r21-inventory ;; "
             "/opt/clusterpilot-releases/20261224-web22-groups) cd /opt/clusterpilot-releases/20261224-r22-groups ;; "
             "/opt/clusterpilot-releases/20261224-web23-groups2) cd /opt/clusterpilot-releases/20261224-r23-groups2 ;; "
             "/opt/clusterpilot-releases/20261224-web24-navigation) cd /opt/clusterpilot-releases/20261224-r24-navigation ;; "
             "/opt/clusterpilot-releases/20261224-web25-preview) cd /opt/clusterpilot-releases/20261224-r25-preview ;; "
             "/opt/clusterpilot-releases/20261224-web26-catalog) cd /opt/clusterpilot-releases/20261224-r26-catalog ;; "
             "/opt/clusterpilot-releases/20261226-web27-paths) cd /opt/clusterpilot-releases/20261226-r27-paths ;; "
             "/opt/clusterpilot-releases/20261229-web28-admin) cd /opt/clusterpilot-releases/20261229-r28-admin ;; "
             "/opt/clusterpilot-releases/20270101-web29-profiles) cd /opt/clusterpilot-releases/20270101-r29-profiles ;; "
             f"/opt/clusterpilot-releases/20261214-web11-globe1) cd {CURRENT}-globe1 ;; "
             f"/opt/clusterpilot-releases/20261214-web11) cd {CURRENT} ;; "
             "*) exit 1 ;; esac; sha256sum --strict -c --quiet SHA256SUMS; "
             "exec python3 -IB current_receipts.py publish", b"")
    return dict(imported=counts, unavailable=failed, total=len(rows),
                states=dict(Counter(r["state"] for r in rows)), published=publish), rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("manager", "source", "target"):
        parser.add_argument("--" + name, required=True, help="existing SSH alias")
    parser.add_argument("--side", choices=["B", "C", "both"], default="both")
    parser.add_argument("--ledger-only", action="store_true")
    args = parser.parse_args()
    hosts = {"A": args.manager, "B": args.source, "C": args.target}
    if len(set(hosts.values())) != 3 or not all(re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]{0,127}", h)
                                                 for h in hosts.values()):
        parser.error("supply three distinct preconfigured host aliases")

    def call(node, command, data):
        ssh = ["ssh", "-T", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-oForwardAgent=no",
               "-oClearAllForwardings=yes", "-oControlPath=none", "-oConnectTimeout=10"]
        return subprocess.run([*ssh, hosts[node], command], input=data, capture_output=True,
                              timeout=75, check=True).stdout

    try:
        info, _ = sync(call, "BC" if args.side == "both" else args.side, not args.ledger_only)
        print(json.dumps(info, sort_keys=True))
        return 2 if info["unavailable"] else 0
    except (ValueError, KeyError, TypeError, OSError, RuntimeError, subprocess.SubprocessError):
        sys.exit("receipt sync incomplete, review A or the authenticated channels")


if __name__ == "__main__":
    sys.exit(main())
