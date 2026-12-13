"""Long P7 control for stock EasyTier. Keep the relay and both service identities.

Only a disposable network is used. A route that appears right after restart
can still disappear later. Measure it, then repeat with a separate publisher.
"""
from contextlib import ExitStack
from pathlib import Path
import tempfile
import time

from easytier_lab import Lab, check, stop
from easytier_membership import Publication
from easytier_shared import shared

MEMBERS = ("Mac", "C")
RELAY = "PublicServer_D"


def run(lab, seconds=100):
    issue = Publication(lab, MEMBERS)
    stop(lab.procs["Watch"])
    signed, _ = issue.publish(1, MEMBERS, ttl=720)
    (issue.signer / "signer.pk8").unlink()
    state = lab.directory / "E"
    issue.call("init", state, lab.network, "E", issue.signer / "public.key", signed)
    shared(lab)
    relay = lab.procs["D"]
    lab.launch_apps()

    def publisher():
        issue.call("render", state)
        issue.call("check", state)
        lab.start("E", ["D"], member_file=state / "members.json", outbound_only=True)
        issue.observe("E")

    def cold(name):
        lab.start(name, ["D"], credential=issue.credentials[name], outbound_only=True)

    def verify_relay():
        check(relay.poll() is None and lab.procs["D"] is relay, "different relay")
        check(not lab.ask("D", "credential", "list")["credentials"], "relay has member records")

    def observe(label, required):
        start = time.monotonic()
        old = None
        success, missing = 0, 0
        while time.monotonic() - start < seconds:
            verify_relay()
            paths = lab.paths(), lab.routes()
            if old != paths:
                print(label, round(time.monotonic() - start, 2), paths, flush=True)
                old = paths
            if lab.path_ready(RELAY):
                response = lab.query()
                if "hostname" in response:
                    success += 1
                elif required:
                    raise RuntimeError("approved read failed with publisher")
                else:
                    check(response.get("error") == "unreachable" and not response.get("sampled_at"),
                          "unexpected response")
                    missing += 1
            else:
                missing += 1
            time.sleep(2)
        print(label, "successful samples", success, "unavailable intervals", missing, flush=True)
        if required:
            check(not missing and success > 0, "interrupted despite active publisher")
        return success, missing

    publisher()
    for m in MEMBERS:
        cold(m)
    lab.verify("baseline", RELAY, 40)
    stop(lab.procs["E"])
    cold("C")
    observe("single member restart with publisher offline", False)
    for m in MEMBERS:
        cold(m)
    verify_relay()
    observe("both cold with publisher offline", False)
    publisher()
    lab.verify("only publisher restored", RELAY, 45)
    cold("C")
    lab.verify("member restarted with publisher", RELAY, 45)
    observe("publisher retained", True)
    lab.verify("final read", RELAY)
    verify_relay()


if __name__ == "__main__":
    with ExitStack() as stack:
        run(Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory()))))
