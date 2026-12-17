"""End-to-end network decisions, EasyTier handshake evidence and service checks.

All credentials are transient. Control TLS uses loopback independently of the
no-TUN EasyTier instances. Application data crosses the actual EasyTier path.
"""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import secrets
import tempfile
import subprocess
import sys
import time

from easytier_lab import Lab, check, stop, wait_for
from easytier_rotation import verify_service_grant
from easytier_shared import shared
from network_managers import Management


def trial(stack, root, forwarded=False):
    ids = tuple("n" + secrets.token_hex(4) for _ in range(11))
    primary, server, third, laptop, publisher, spare, relay, other, source, target, guest = ids
    lab = Lab(stack, root, nodes=sorted(ids), origin=source, dest=target)
    lab.launch_apps(discard_idle=True, allow_hostname=False)
    app_pids = [lab.procs[k] for k in ("go", "rust")]
    # The original issuer does not run. Each device retains its own
    # transient private credential. Only public fields enter the plan.
    group = Management(lab)
    credentials, public = {}, {}
    for n in source, target, guest:
        private = root / ("member-" + n)
        private.mkdir(mode=0o700)
        result = subprocess.run([os.environ["CP_LINKS"], "member-keygen"], cwd=private,
                                capture_output=True, check=True, timeout=5)
        credentials[n] = (private / "member.credential").read_text()
        metadata = json.loads(result.stdout)
        check(set(metadata) == {"pubkey"} and credentials[n] not in result.stdout.decode(),
              "unexpected member-keygen output")
        now = int(time.time())
        public[n] = dict(id="lab-" + n, pubkey=metadata["pubkey"], created_at_unix=now, expiry_unix=now + 600)
    for n in (*ids[:6], source, target, guest):
        group.device(n, credential=public.get(n))
    if forwarded:
        # A separate, pre-provisioned control path through the mesh. It
        # forwards to an ordinary member's network listener only.
        remote_port = int(group.nodes[source]["sync"].split(":")[1])
        lab.forwards[guest] = (lab.port(), source, remote_port)
        lab.listening[source] = remote_port

    def contact(n, only):
        return dict(id=n, endpoint=lab.url[n].removeprefix("tcp://"), domain="site-" + n, relay_only=only)

    group.bootstrap(ids[:6], [primary, server, third], [publisher, spare],
                    [contact(publisher, False), contact(relay, True)])
    for n in ids[:6]:
        group.start(n)
    group.stop(primary)
    transition = group.candidate()
    transition["managers"] = [server, third, laptop]
    group.approve(server, transition, owner=True)
    group.stop(server)
    change = group.candidate()
    change["devices"].extend(group.nodes[n] for n in (source, target, guest))
    group.approve(laptop, change)
    approved = group.export(laptop)
    for n in source, target, guest:
        group.install(n, approved)
        group.start(n)
    group.start(primary)
    group.start(server)
    group.converged(transition["managers"])

    def project(n, peers):
        expected = sum(bool(d["credential"]) for d in group.plan["devices"])
        check(group.call("check", n)["active_members"] == expected, "incomplete quorum projection")
        file = group.root / n / "members.json"
        check("secret" not in file.read_text(), "sensitive material in membership")
        lab.start(n, peers, member_file=file, outbound_only=bool(peers))
        grants = lab.ask(n, "credential", "list")["credentials"]
        check({row["credential_id"] for row in grants} ==
              {d["credential"]["id"] for d in group.plan["devices"] if d["credential"]}, "wrong running grant set")
        check(all(not row["allow_relay"] and not row["reusable"] and not row["groups"]
                  and not row["allowed_proxy_cidrs"] for row in grants), "unexpected network grant")

    def start(n, peers, key=None, outbound=True):
        lab.start(n, peers, credential=credentials[key or n], outbound_only=outbound)
        group.call("observer", n, lab.cli, str(lab.rpc[n]))

    def verified(label, via):
        hop = "DIRECT" if via == "direct" else "PublicServer_" + via
        def current_proof():
            if not lab.path_ready(hop):
                return None
            observation = group.call("path", source, target)
            if observation["state"] == "unknown":
                print(label, "waiting for both signed observations", observation["reason"], flush=True)
                return None
            check(observation["state"] == ("direct" if via == "direct" else "relay"),
                  label + " inconsistent classification")
            return observation

        proof = wait_for(label + " signed path", current_proof, 45)
        check(proof["via"] == via and proof["head"] == group.head and proof["both_credentials_observed"]
              and not proof["service_verified"], label + " wrong evidence")
        raw = json.dumps(proof)
        check(not any(text in raw for text in [*lab.ip.values(), *lab.url.values(),
              *(m["pubkey"] for m in public.values()), *credentials.values()]), "observer leaked identity")
        if via != "direct":
            check(not lab.ask(via, "credential", "list")["credentials"], "foreign relay got membership")
        return proof["binding"]

    group.call("render", laptop, fail=True)
    check(not (group.root / laptop / "members.json").exists(), "manager implicitly became publisher")
    project(publisher, [])
    start(source, [publisher], outbound=False)
    start(target, [source, publisher], outbound=False)
    first = verified("direct", "direct")
    verify_service_grant(lab)
    app_pids[1] = lab.procs["rust"]
    lab.verify("quorum-approved direct peers", "DIRECT")

    # Same name and address, a different valid credential. IP and route
    # checks alone cannot distinguish this from the approved target.
    start(target, [source, publisher], key=guest, outbound=False)
    wait_for("different registered key at same address", lambda: lab.path_ready("DIRECT"), 35)
    group.call("probe", source, target, fail=True)
    group.call("probe", target, source, fail=True)
    start(target, [source, publisher], outbound=False)
    check(verified("target restarted", "direct") != first, "stale runtime proof reused")

    # Moving an address without a decision is rejected. No source restart.
    old_ip = lab.ip[guest]
    lab.ip[guest] = "10.245.77.211"
    lab.start(guest, [publisher], credential=credentials[guest])
    group.call("observer", guest, lab.cli, str(lab.rpc[guest]), fail=True)
    change = group.candidate()
    next(d for d in change["devices"] if d["id"] == guest)["ipv4"] = lab.ip[guest]
    group.approve(third, change)
    group.call("observer", guest, lab.cli, str(lab.rpc[guest]))
    check(old_ip != lab.ip[guest], "address did not change")
    if forwarded:
        group.stop(guest)
        change = group.call("draft", laptop, "contacts", group.file(list(reversed(group.plan["contacts"]))))
        group.approve(laptop, change)
        check(not group.caught_up(guest), "missed broadcast was already received")
        for n in [primary, server, third, laptop]:
            group.stop(n)
        wait_for("guest target route", lambda: any(
            peer["ipv4"] == lab.ip[source] for peer in lab.ask(guest, "peer")), 30)
        port = str(lab.forwards[guest][0])
        group.call("sync-via", guest, target, port, fail=True)
        check(not group.caught_up(guest), "wrong peer accepted through forward")
        report = group.call("sync-via", guest, source, port)
        check(report["head"] == group.head and source in report["saved"], "no forwarded receipt")
        stop(lab.procs[guest])
        group.call("sync-via", guest, source, port, fail=True)
        print("missed decision recovered through EasyTier from non-manager, no fallback on loss",
              report["head"]["version"], report["head"]["digest"][:12], flush=True)
        for n in [primary, server, third, laptop, guest]:
            group.start(n)
    stop(lab.procs[guest])
    lab.verify("unrelated route during address update", "DIRECT")
    print("same address with wrong key rejected, signed address move accepted", flush=True)

    # Switch the publisher, then eliminate every manager. The application
    # and endpoints still use separate permissions. No EasyTier issuer runs.
    change = group.candidate()
    change["publishers"] = [spare]
    change["contacts"] = [contact(relay, True), contact(other, True)]
    change["devices"] = [d for d in change["devices"] if d["id"] != guest]
    group.approve(laptop, change, owner=True)
    group.converged(transition["managers"])
    check(json.loads((group.root / publisher / "members.json").read_text()) == {}, "retired file still active")
    group.call("check", publisher, fail=True)
    for n in [primary, server, third, laptop]:
        group.stop(n)
    for n in [source, target, publisher]:
        stop(lab.procs[n])
    if forwarded:
        # Change no connector, key or client process during the outage.
        # Both candidate URLs come from each recipient's signed decision.
        group.call("contacts", laptop, fail=True)
        group.call("contacts", source, group.file({"pubkey": public[guest]["pubkey"]}), fail=True)

        def approved_peers(n):
            fields = [] if n == spare else [group.file({"pubkey": public[n]["pubkey"]})]
            cfg = group.call("contacts", n, *fields)
            check(cfg["head"] == group.head and cfg["device"] == n and cfg["ipv4"] == lab.ip[n],
                  "wrong startup input")
            check(cfg["peers"] == [dict(id=x, url=lab.url[x]) for x in (relay, other)],
                  "unapproved startup contacts")
            return [p["id"] for p in cfg["peers"]]

        shared(lab, relay)
        project(spare, approved_peers(spare))
        for n in source, target:
            start(n, approved_peers(n))
        verified("start from stored contacts", relay)
        lab.verify("stored contacts", "PublicServer_" + relay)
        shared(lab, other)
        processes = [lab.procs[n] for n in (source, target, spare)]

        def both_ready():
            return all({row["url"]["url"] for row in lab.ask(n, "connector", "list")
                        if row["status"] == 0} == {lab.url[relay], lab.url[other]}
                       for n in (source, target, spare))

        wait_for("both stored contacts ready", both_ready, 40)
        began = time.monotonic()
        stop(lab.procs[relay])
        verified("automatic failover", other)
        recovered = lab.verify("automatic failover", "PublicServer_" + other)
        elapsed = time.monotonic() - began
        check(elapsed <= 45 and all(p.poll() is None for p in processes), "recovery missed budget or restarted")
        print("stored contacts recovery_ms", round(elapsed * 1000), recovered["request_id"], flush=True)
        for n in source, target, spare, other:
            stop(lab.procs[n])
    for via in relay, other:
        shared(lab, via)
        project(spare, [via])
        for n in source, target:
            start(n, [via])
        for phase, restart in (("initial", None), ("cold target", target), ("cold source", source)):
            if restart:
                start(restart, [via])
            verified(phase, via)
            last = lab.verify(phase + " without managers", "PublicServer_" + via, 45)
            check(all(p.poll() is None for p in app_pids), "application restarted during network change")
        stop(lab.procs[via])
        wait_for("lost all approved paths", lambda: lab.paths() == (None, None), 45)
        group.call("probe", source, target, fail=True)
        unknown = group.call("path", source, target)
        check(unknown["state"] == "unknown" and "via" not in unknown and
              not unknown["service_verified"], "loss retained a verified path")
        lost = lab.query()
        check(lost.get("error") == "unreachable" and lost.get("last_success_at") == last["sampled_at"]
              and "hostname" not in lost, "stale result during partition")
        print("no route, last success preserved", lost["request_id"], flush=True)
        for n in source, target, spare:
            stop(lab.procs[n])
    print("distributed network trial passed", group.head["version"], group.head["digest"][:12], flush=True)


if __name__ == "__main__":
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="cp-managed-mesh-") as folder, ExitStack() as stack:
        trial(stack, Path(folder), forwarded="--sync-via" in sys.argv[1:])
