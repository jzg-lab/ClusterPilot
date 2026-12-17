"""Separate traffic forwarding from admission in a disposable, loopback-only network.

The original issuer and B are offline at cold start. D only forwards. E is a
dedicated trust publisher without a listener. Application revocation on C is
mandatory even when the overlay still shows the withdrawn device.
"""

from contextlib import ExitStack
from pathlib import Path
import json
import socket
import tempfile
import time

from easytier_lab import Lab, check, stop, wait_for
from easytier_membership import Publication
from easytier_shared import shared

MEMBERS = ("Mac", "C")
HOP = "PublicServer_D"


def trial(lab):
    issue = Publication(lab, MEMBERS)
    stop(lab.procs["Watch"])
    d = lab.directory
    lab.launch_apps()
    shared(lab)

    def halt(*names):
        for n in names:
            stop(lab.procs[n])

    def cold():
        for n in MEMBERS:
            lab.start(n, ["D"], credential=issue.credentials[n])

    def seen(name, member):
        return any(p["ipv4"] == lab.ip[member] for p in lab.ask(name, "peer"))

    def contact(name):
        path = d / name
        issue.call("render", path)
        issue.call("check", path)
        lab.start(
            name, ["D"] if name == "E" else [], member_file=path / "members.json", outbound_only=name == "E"
        )
        return issue.observe(name)

    def independent():
        check(
            lab.procs["Watch"].poll() is not None and lab.procs["B"].poll() is not None, "unexpected issuer"
        )
        check(not lab.ask("D", "credential", "list")["credentials"], "relay has member records")
        for name in ("E", *MEMBERS):
            check(
                [row["url"]["url"] for row in lab.ask(name, "connector", "list")] == [lab.url["D"]],
                "unexpected contact",
            )

    def revoke_service():
        # C's already authorized operator applies a higher, narrower policy.
        stop(lab.procs["rust"])
        path = Path(lab.node_config)
        node = json.loads(path.read_bytes())
        node["callers"][0]["read_hostname"] = False
        node["version"] += 1
        path.write_text(json.dumps(node))
        lab.spawn("rust", [lab.rust_bin, lab.node_config])

        def ready():
            with socket.create_connection(("127.0.0.1", lab.target), timeout=1):
                return True

        wait_for("target with withdrawn caller", ready, 8)

    def verify_denial(stage, require_target=False):
        reply = lab.query()
        rid = reply["request_id"]
        check("hostname" not in reply and not reply.get("sampled_at"), "revoked caller received data")

        def records(name):
            return [
                r for r in map(json.loads, (d / name).read_text().splitlines()) if r["request_id"] == rid
            ]

        source = records("go.jsonl")
        check(len(source) == 1 and source[0]["result"] == reply["error"], "source audit")
        target = records("rust.jsonl")
        if reply["error"] == "forbidden":
            check(
                len(target) == 1
                and target[0]["result"] == "forbidden"
                and target[0]["version"] == 2
                and "hostname" not in target,
                "target must refuse before sampling",
            )
        else:
            check(
                not require_target and reply["error"] == "unreachable" and not target,
                "unexpected outcome for withdrawn identity",
            )
        print(stage, rid, reply["error"], "target records", len(target), flush=True)

    # Both decisions are made up front, before the simulated outage.
    v1, _ = issue.publish(1, MEMBERS, ttl=52)
    v2, _ = issue.publish(2, ["C"], ttl=300)
    expires = json.loads(v1.read_bytes())["policy"]["expires_unix"]
    for name in ("B", "E"):
        issue.call("init", d / name, lab.network, name, issue.signer / "public.key", v1)
    contact("B")
    for n in MEMBERS:
        lab.start(n, ["B"], credential=issue.credentials[n])
    lab.verify("first contact", "B")
    halt("B", *MEMBERS)

    contact("E")
    cold()
    independent()
    lab.verify("A/B absent, outgoing E, both devices restarted", HOP, 30)
    independent()

    # Keep the mesh untouched while withdrawing the business authorization.
    revoke_service()
    lab.wait_for_forward("Mac", HOP, lab.domain, d / "test-ca.pem")
    verify_denial("business withdrawal, path intact", require_target=True)
    check(lab.path_ready(HOP), "lost control path during service withdrawal")
    original = (d / "E" / "members.json").read_bytes()
    halt("E")
    issue.call("apply", d / "E", v2)
    issue.call("apply", d / "E", v1, fail=True)
    (d / "E" / "members.json").write_bytes(original)
    issue.call("check", d / "E", fail=True)
    status = contact("E")
    issue.review({"B": "missing", "E": "match"}, {"E": status})
    wait_for("retained C", lambda: seen("E", "C"), 25)
    print("v2 loaded, existing paths", lab.paths(), flush=True)
    verify_denial("business denial after E v2")

    halt(*MEMBERS)
    wait_for("old peer entries cleared", lambda: all(not seen("E", n) for n in MEMBERS), 75)
    cold()
    independent()
    wait_for("retained C after cold start", lambda: seen("E", "C"), 25)

    def observe(stage):
        time.sleep(4)
        print(stage, "Mac visible from E", seen("E", "Mac"), lab.paths(), lab.routes(), flush=True)
        verify_denial(stage)

    observe("after restarting both devices")
    time.sleep(max(0, expires + 2 - time.time()))
    observe("after v1 expiry")
    halt("Mac")
    lab.start("Mac", ["D"], credential=issue.credentials["Mac"])
    observe("fresh device after v1 expiry")
    check(seen("E", "C"), "lost retained C")
    independent()
    print("service withdrawal enforced, network revocation not certified", flush=True)


if __name__ == "__main__":
    with ExitStack() as stack:
        trial(Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory()))))
