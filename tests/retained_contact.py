"""P7. Repeat the cold-start gap with a signed roster and a forwarding-only D.

The cold member starts with no reachable contact. Only the existing D
connector is brought back. Neither owner nor issuer returns during this run.
Uses the stock loopback lab, never the member's host network or real records.
"""
from contextlib import ExitStack
from pathlib import Path
import json
import subprocess
import tempfile
import time

from easytier_lab import LOOP, Lab, check, stop, wait_for
from easytier_membership import Publication
from easytier_shared import shared
from retained_path import confirmed_read
from retained_read import Fixture
from retained_reader import sample

RELAY = "PublicServer_D"


def trial(stack):
    root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
    lab = Lab(stack, root)
    fixture = Fixture(stack, LOOP, lab.target, target="C")
    members = ("Mac", "C")
    issuer = Publication(lab, members)
    stop(lab.procs["Watch"])
    order, _ = issuer.publish(1, members, ttl=420)
    for name in ("B", "F"):
        issuer.call("init", root / name, lab.network, name, issuer.signer / "public.key", order)
        issuer.call("render", root / name)
    (issuer.signer / "signer.pk8").unlink()
    lab.start("B", member_file=root / "B/members.json")
    issuer.observe("B")
    for member in members:
        lab.start(member, ["B", "D"], credential=issuer.credentials[member])

    def connected(name):
        return any(row["url"]["url"] == lab.url["D"] and row["status"] == 0
                   for row in lab.ask(name, "connector", "list"))

    def read(label, hop, deadline):
        def ready():
            if hop == RELAY:
                if not all(connected(n) for n in ("C", "Mac", "F")):
                    return False
                check(lab.procs["B"].poll() is not None and lab.procs["Watch"].poll() is not None,
                      "old issuer present")
            return lab.path_ready(hop)

        wait_for(label + " both routes", ready, max(0, deadline - time.monotonic()))
        lab.wait_for_forward("Mac", hop, fixture.domain, fixture.cert, max(0, deadline - time.monotonic()))
        fixture.challenge()
        confirmed_read(label, ready, lambda: fixture.check(sample(
            LOOP, lab.forward, fixture.project, fixture.key, fixture.cert.read_text())), deadline, spacing=.35)

    read("initial", "B", time.monotonic() + 35)
    shared(lab)
    lab.start("F", ["D"], member_file=root / "F/members.json", outbound_only=True)
    issuer.observe("F")
    wait_for("independent contact warm", lambda: all(connected(n) for n in ("Mac", "C", "F")), 35)
    stop(lab.procs["B"])
    read("retained", RELAY, time.monotonic() + 45)
    start = time.monotonic()
    stop(lab.procs["C"])
    lab.start("C", ["B"], credential=issuer.credentials["C"])
    # Force one endpoint to miss the standby for several observations.
    # Its old peer entry on the other endpoint cannot authorize a sample.
    prior = fixture.log.read_bytes()
    try:
        confirmed_read("missing standby", lambda: connected("C") and lab.path_ready(RELAY),
                       lambda: check(False, "read while disconnected"), time.monotonic() + 3, spacing=.3)
    except TimeoutError:
        pass
    else:
        raise RuntimeError("missing contact looked ready")
    check(fixture.log.read_bytes() == prior and not connected("C"), "unexpected sample while offline")
    subprocess.run([lab.cli, "-p", f"{LOOP}:{lab.rpc['C']}", "connector", "add", lab.url["D"]],
                   capture_output=True, check=True, timeout=5)
    read("cold after delayed standby", RELAY, start + 75)
    print("cold through new sample ms", round(1000 * (time.monotonic() - start)), flush=True)
    fixture.revoke()
    read("after withdrawal", RELAY, time.monotonic() + 30)
    fixture.restart()
    read("after restart", RELAY, time.monotonic() + 30)
    rows = [json.loads(line) for line in fixture.log.read_text().splitlines()]
    check([row["result"] for row in rows] == ["ok"] * 3 + ["forbidden"] * 2 and
          {row["request_id"] for row in rows} == fixture.seen, "unexpected execution count")
    check(not lab.ask("D", "credential", "list")["credentials"], "D must remain forwarding-only")


if __name__ == "__main__":
    with ExitStack() as stack:
        trial(stack)
