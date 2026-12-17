"""Use one stock, untrusted shared relay. Only the endpoints hold the network identity.

This local test uses loopback-only, no-TUN instances and disposable identities.
"Watch" simulates the existing network administrator A, never a second application source.
"""

from contextlib import ExitStack
from pathlib import Path
import json
import subprocess
import secrets
import tempfile
import time

from easytier_lab import Lab, LOOP, check, stop, wait_for
from easytier_membership import Publication


def shared(lab, relay="D"):
    cfg = lab.directory / (relay + "-relay.toml")
    cfg.write_text('instance_id = "' + lab.instances[relay] + '"\n')
    args = [
        lab.core,
        "-c",
        str(cfg),
        "--network-name",
        "independent-" + secrets.token_hex(12),
        "--instance-name",
        "cp-lab-" + relay,
        "--hostname",
        relay,
        "--no-tun",
        "--secure-mode",
        "true",
        "--private-mode",
        "false",
        "--disable-upnp",
        "--disable-udp-hole-punching",
        "--disable-tcp-hole-punching",
        "--disable-ipv6",
        "--disable-p2p",
        "--stun-servers",
        "--stun-servers-v6",
        "--accept-dns",
        "false",
        "--rpc-portal",
        f"{LOOP}:{lab.rpc[relay]}",
        "--listeners",
        lab.url[relay],
        "--relay-network-whitelist",
        lab.network,
        "--foreign-relay-bps-limit",
        "1048576",
        "--disable-kcp-input",
        "--disable-quic-input",
        "--disable-relay-kcp",
    ]
    lab.spawn(relay, args, ET_NETWORK_SECRET=secrets.token_hex(32))
    wait_for("shared relay", lambda: lab.ask(relay, "node"), 8)


def trial(lab):
    members = ("C", "Mac")
    # Start with a single issuer as in the original deployment.
    issuer = Publication(lab, members)
    stop(lab.procs["Watch"])
    signed, _ = issuer.publish(1, members, ttl=420)
    for role in ("B", "Watch"):
        issuer.call("init", lab.directory / role, lab.network, role, issuer.signer / "public.key", signed)

    def start_auth(role, peers, trust=True):
        if not trust:
            lab.start(role, peers, member_file=lab.directory / "empty-store.json")
            return
        issuer.call("render", lab.directory / role)
        lab.start(role, peers, member_file=lab.directory / role / "members.json")
        issuer.observe(role)

    def start_members(peers):
        for n in members:
            lab.start(n, peers, credential=issuer.credentials[n])

    def add(role, peer):
        subprocess.run(
            [lab.cli, "-p", f"{LOOP}:{lab.rpc[role]}", "connector", "add", lab.url[peer]],
            check=True,
            timeout=5,
            capture_output=True,
        )

    def attach(role):
        result = lab.ask(role, "connector", "list")
        original = {r["url"]["url"] for r in result}
        check(lab.url["D"] not in original, "duplicate relay")
        add(role, "D")
        wait_for(
            "second connector",
            lambda: {r["url"]["url"] for r in lab.ask(role, "connector", "list")}
            == original | {lab.url["D"]},
            10,
        )

    lab.launch_apps()

    def local_ready():
        import socket

        with socket.create_connection((LOOP, lab.local), timeout=1):
            return True

    wait_for("local caller", local_ready, 10)
    shared(lab)
    start_auth("B", [])
    start_auth("Watch", ["B"], False)
    start_members(["B"])
    lab.verify("single contact", "B")
    for role in ("Watch", "C", "Mac"):
        attach(role)
    for role in ("Watch", "C", "Mac"):
        wait_for(
            "standby session",
            lambda: any(
                r["url"]["url"] == lab.url["D"] and r["status"] == 0
                for r in lab.ask(role, "connector", "list")
            ),
            20,
        )
        check(
            lab.url["D"] not in (lab.directory / (role + ".toml")).read_text(),
            "connector changed startup file",
        )
    attach("B")
    subprocess.run(
        [lab.cli, "-p", f"{LOOP}:{lab.rpc['C']}", "connector", "remove", lab.url["B"]],
        check=True,
        timeout=5,
        capture_output=True,
    )
    wait_for(
        "only standby configured",
        lambda: [r["url"]["url"] for r in lab.ask("C", "connector", "list")] == [lab.url["D"]],
        10,
    )
    # Removing a connector does not necessarily close its existing socket.
    # Start only the one member with D to avoid mistaking a retained link for failover.
    lab.start("C", ["D"], credential=issuer.credentials["C"])
    lab.wait_for_forward("Mac", "PublicServer_D", lab.domain, lab.directory / "test-ca.pem", 35)

    # The pooled connection may already be dead. In that case the next
    # distinct read must use a fresh connection without restarting the caller.
    def records(path):
        return [json.loads(s) for s in (lab.directory / path).read_text().splitlines()]

    old = lab.query()
    if "error" in old:
        check(old["error"] == "unreachable" and not old.get("sampled_at"), "unexpected failure")
        print("lost transport", old["request_id"], old["failure_phase"], flush=True)
    count = len(records("go.jsonl"))
    new = lab.verify("C cold start via standby", "PublicServer_D", 18)
    check(
        new["request_id"] != old["request_id"] and len(records("go.jsonl")) == count + 1,
        "new read did not recover after loss",
    )
    prior = [e for e in records("rust.jsonl") if e["request_id"] == old["request_id"]]
    check(len(prior) <= 1, "resubmitted the old read")
    if "error" not in old:
        check(len(prior) == 1 and prior[0]["sampled_at"] == old["sampled_at"], "missing sample")
    add("C", "B")
    wait_for(
        "restored C to B",
        lambda: any(p["hostname"] == "B" and p["cost"] == "p2p" for p in lab.ask("C", "peer")),
        20,
    )
    for n in ("B", "Watch", "C", "Mac"):
        stop(lab.procs[n])
    # Only the shared relay remains. No issuer, no authorization records on D.
    start_auth("Watch", ["D"], False)
    start_members(["D"])
    time.sleep(8)
    check(lab.paths() == (None, None), "unexpected credential-only path with an empty authority")
    print("empty A after cold start", lab.paths(), lab.routes(), flush=True)
    stop(lab.procs["Watch"])
    start_auth("Watch", ["D"])
    lab.verify("B absent, A publishes verified public entries", "PublicServer_D", 45)
    stop(lab.procs["Watch"])
    for n in members:
        stop(lab.procs[n])
    start_members(["D"])
    time.sleep(10)
    check(lab.paths() == (None, None), "review trust behavior without active authorities")
    print("A and B absent, credential-only cold start", lab.paths(), lab.routes(), flush=True)
    start_auth("B", [])
    for n in members:
        add(n, "B")
    lab.verify("only original B publishes", "B", 40)
    stop(lab.procs["D"])
    lab.verify("D removed, B retained", "B")


if __name__ == "__main__":
    with ExitStack() as stack:
        trial(Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory()))))
