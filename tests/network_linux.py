"""Opt-in real TUN trial. Run only inside a dedicated disposable Linux VM.

Each random identity has a private network namespace without a default route.
The network daemons listen on their assigned EasyTier address, never loopback
or the underlay. No internet, real machines or production identities required.
"""
from contextlib import ExitStack
from concurrent.futures import ThreadPoolExecutor
import ipaddress
import json
import math
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import threading
import tempfile
import time

from easytier_linux_lab import NamespaceLab, command
from easytier_lab import Lab, check, stop, wait_for
from easytier_shared import shared
from network_managers import Management

SLOW_TCG = os.environ.get("CP_LAB_TCG") == "1"


class MeshManagement(Management):
    def prefix(self, name):
        return [] if name == self.owner else ["ip", "netns", "exec", self.lab.ns[name]]

    def start(self, name):
        proc = "network-" + name
        self.lab.scope[proc] = self.lab.ns[name]
        endpoint = self.nodes[name]["sync"]
        self.lab.spawn(proc, [self.tool, "serve", self.root / name, endpoint])

        def ready():
            check(self.lab.procs[proc].poll() is None, "control process stopped")
            return endpoint.encode() in command(*self.prefix(name), "ss", "-lnH", "-t").stdout

        wait_for("network endpoint on TUN only", ready, 10)

    def update_overlay_filter(self, name, create=False):
        # Only the disposable lab namespace has this table and interface.
        # Return from our chain for enrolled IPs. Never grant a service or
        # override an existing host firewall. Expired entries age out locally.
        data = self.call("ingress", name)
        check(data["ipv4"] == self.lab.ip[name], "unconfirmed local interface")
        allowed = {}
        for entry in data["sources"]:
            ip = ipaddress.IPv4Address(entry["ipv4"])
            check(ip.is_private, "non-private overlay address")
            ttl = int(entry["expires_unix"] - time.time())
            if ttl > 0:
                allowed[str(ip)] = ttl
        table = "inet cp_trial"
        statements = []
        if create:
            statements.extend([
                f"create table {table}",
                f"add set {table} members {{ type ipv4_addr; flags timeout; }}",
                f"add chain {table} check_member {{ type filter hook input priority -10; policy accept; }}",
                f'add rule {table} check_member iifname "cplab0" ip saddr @members return',
                f'add rule {table} check_member iifname "cplab0" counter drop',
            ])
        else:
            statements.append(f"flush set {table} members")
        if allowed:
            values = ", ".join(f"{ip} timeout {ttl}s" for ip, ttl in allowed.items())
            statements.append(f"add element {table} members {{ {values} }}")
        rule = ("\n".join(statements) + "\n").encode()
        command(*self.prefix(name), "nft", "-c", "-f", "-", input=rule)
        command(*self.prefix(name), "nft", "-f", "-", input=rule)
        snapshot = command(*self.prefix(name), "nft", "-j", "list", "set", "inet", "cp_trial", "members")
        sets = [row["set"] for row in json.loads(snapshot.stdout)["nftables"] if "set" in row]
        check(len(sets) == 1, "missing installed address set")
        installed = {entry["elem"]["val"] for entry in sets[0].get("elem", [])}
        check(installed == set(allowed), "installed filter differs from local decision")
        check(self.call("ingress", name) == data, "decision changed during filter installation")
        return data["head"], allowed

    def follow_next(self, name, ready):
        # Run on the receiver using its own verified store only. There is no
        # manager-supplied device ID, address list, command or update signal.
        before = self.call("ingress", name)["head"]
        ready.set()
        deadline = time.monotonic()+25
        while time.monotonic() < deadline:
            after = self.call("ingress", name)["head"]
            if after != before:
                check(after["version"] > before["version"], "reverted local filter")
                applied, allowed = self.update_overlay_filter(name)
                return applied, allowed, time.monotonic()
            time.sleep(.1)
        raise TimeoutError("no signed change received by the overlay filter")

    def dropped(self, name):
        data = command(*self.prefix(name), "nft", "-j", "list", "chain", "inet", "cp_trial", "check_member")
        return sum(expr["counter"]["packets"] for entry in json.loads(data.stdout)["nftables"]
                   for expr in entry.get("rule", {}).get("expr", []) if "counter" in expr)


def warm_pair(stack, lab, origin, target):
    """Create two ordinary TCP sockets on the real isolated overlay."""
    def make_socket(name):
        with open("/proc/self/ns/net", "rb") as home, open("/run/netns/" + lab.ns[name], "rb") as other:
            try:
                os.setns(other.fileno())
                sock = stack.enter_context(socket.socket())
            finally:
                os.setns(home.fileno())
        sock.settimeout(4)
        sock.bind((lab.ip[name], 0))
        return sock

    listener = make_socket(target)
    listener.listen(1)
    sender = make_socket(origin)
    sender.connect(listener.getsockname())
    reader, address = listener.accept()
    stack.enter_context(reader)
    reader.settimeout(2)
    check(address[0] == lab.ip[origin], "TCP connection did not use the approved address")

    def exchange(byte, blocked=False):
        sender.sendall(byte)
        try:
            data = reader.recv(1)
        except TimeoutError:
            check(blocked, "live connection unexpectedly stalled")
            return
        check(not blocked and data == byte, "unexpected data on existing connection")

    exchange(b"a")
    return exchange


def trial(stack, d, warm=False, follow=False):
    ids = tuple("g" + secrets.token_hex(3) for _ in range(10))
    old, left, right, incoming, pub, spare, source, target, guest, relay = ids
    members = ids[:8]
    managers = ids[:3]
    future = (left, right, incoming)
    lab = NamespaceLab(stack, d, members=sorted(ids), origin=source, dest=target)
    group = MeshManagement(lab)
    keys = {}
    for n in ids:
        check(not command("ip", "-n", lab.ns[n], "route", "show", "default").stdout, "unexpected external route")
        if n == relay:
            continue
        admission = None
        if n not in (pub, spare):
            path = d / ("keys-" + n)
            path.mkdir(mode=0o700)
            raw = command(*group.prefix(n), os.environ["CP_LINKS"], "member-keygen", cwd=path).stdout
            keys[n] = (path / "member.credential").read_text()
            now = int(time.time())
            # Keep the source, target and managers live past the guest's
            # deliberately shorter grant when QEMU TCG stretches wall time.
            lifetime = 1800 if SLOW_TCG else 600
            admission = dict(id="member-" + n, pubkey=json.loads(raw)["pubkey"],
                             created_at_unix=now, expiry_unix=now + lifetime)
        group.device(n, credential=admission, sync=f"{lab.ip[n]}:7412")

    def contact(n):
        return dict(id=n, domain="site-" + n, relay_only=n == relay,
                    endpoint=lab.url[n].removeprefix("tcp://"))

    # The emulator runs under QEMU TCG and needs several times the native
    # wall clock for the same setup. Keep its signed plan live long enough to
    # complete the later expiry checks. Native acceptance keeps the original
    # eight-minute lease and its timing expectations.
    group.bootstrap(members, managers, (pub, spare), (contact(pub), contact(relay)),
                    ttl=1800 if SLOW_TCG else 480)
    shared(lab, relay)

    def publish(n, peers):
        group.call("check", n)
        lab.start(n, peers, auto=False, member_file=group.root / n / "members.json")
        rows = lab.ask(n, "credential", "list")["credentials"]
        allowed = {d["credential"]["id"] for d in group.plan["devices"] if d.get("credential")}
        check({r["credential_id"] for r in rows} == allowed, "running publication differs")
        group.call("observer", n, lab.cli, str(lab.rpc[n]))

    def join(n, peers):
        lab.start(n, peers, auto=False, credential=keys[n])
        group.start(n)

    def proof(hop, timeout=None):
        timeout = (150 if SLOW_TCG else 45) if timeout is None else timeout
        wait_for("both directions", lambda: lab.path_ready(hop), timeout)
        for n in (source, target):
            group.call("observer", n, lab.cli, str(lab.rpc[n]))
        deadline = time.monotonic() + timeout
        attempts = 0
        while True:
            attempts += 1
            try:
                proof = group.call("probe", source, target)
                break
            except RuntimeError as error:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError(
                        f"bidirectional path proof did not stabilize after {attempts} attempts: {error}"
                    ) from error
                print("path proof retry", attempts, str(error)[:180], flush=True)
                time.sleep(min(.5, remaining))
        check(proof["via"] == hop.removeprefix("PublicServer_") and proof["head"] == group.head,
              "unverified observations on TUN")
        check(not lab.ask(relay, "credential", "list")["credentials"], "relay became a publisher")

    publish(pub, [relay])
    publish(spare, [relay])
    for n in (pub, spare):
        group.start(n)
    for n in (old, left, right, incoming, source, target):
        join(n, [pub, relay] if n in (source, target) else [relay])
    group.converged(managers, 50)
    check(group.call("publications", left)["all_metadata_match"], "initial runtime not confirmed")
    # Both application ports and all management ports use only the overlay.
    Lab.launch_apps(lab, target_ip=lab.ip[target], dial_ip=lab.ip[target], discard_idle=True)
    hop = wait_for("mutual path", lambda: next((h for h in (pub, "PublicServer_"+relay)
                                            if lab.path_ready(h)), None), 35)
    proof(hop)
    lab.verify("TUN baseline", hop, 30)
    for n in (old, left):
        group.stop(n)
        stop(lab.procs[n])
    candidate = group.call("draft", right, "managers", *future)
    path = group.file(candidate)
    digest = group.call("review", right, path)["digest"]
    auth = group.file(group.call("designate", group.owner, path, digest))
    group.call("approve", right, path, digest, auth, fail=True)
    check(group.caught_up(right), "partition committed with one vote")
    join(left, [relay])
    wait_for("two managers recovered", lambda: any(
        p["ipv4"] == lab.ip[left] for p in lab.ask(right, "peer")), 30)
    group.approve(right, candidate, owner=True)
    check(group.caught_up(incoming), "new manager missed broadcast")
    # The guest is only invited here. Start its short lease at publication,
    # so slow VM setup does not consume the expiry window before admission.
    guest_credential = group.nodes[guest]["credential"]
    guest_credential["created_at_unix"] = int(time.time())
    # Exercise a *member* expiring while the signed network plan and every
    # unrelated credential are still valid. Waiting for a 600s member under
    # a 480s native plan would instead test the entire network expiring.
    guest_credential["expiry_unix"] = guest_credential["created_at_unix"] + (600 if SLOW_TCG else 300)
    remaining = min(group.plan["expires_unix"], *(d["credential"]["expiry_unix"]
                    for d in group.plan["devices"] if d.get("credential"))) - guest_credential["expiry_unix"]
    check(remaining >= 60, "insufficient independent lease for post-expiry observation")
    print("guest expiry before independent lease ends, margin_s", remaining, flush=True)
    change = group.call("draft", incoming, "add", group.file(group.nodes[guest]))
    group.approve(incoming, change)
    group.install(guest, group.export(right))
    group.stop(spare)
    stop(lab.procs[spare])
    publish(spare, [relay])
    group.start(spare)
    join(guest, [relay])
    join(old, [relay])
    group.converged(future, 50)
    report = {}
    def publication_matches():
        nonlocal report
        report = group.call("publications", incoming)
        return report["head"] == group.head and report["publishers"].get(spare, {}).get("status") == "match"
    try:
        wait_for("reloaded publisher runtime confirmation", publication_matches, 40)
    except TimeoutError as error:
        raise TimeoutError(f"{error}; last publisher report={report}") from error
    check(report["head"] == group.head and report["publishers"][spare]["status"] == "match"
          and not report["public_keys_verified_by_rpc"], "reloaded publisher not confirmed")
    print("TUN publisher runtime after the join", [report["publishers"][n]["status"] for n in (pub, spare)],
          flush=True)
    head, allowed = group.update_overlay_filter(target, create=True)
    check(head == group.head and lab.ip[guest] in allowed, "missing permitted client")
    check(group.call("confirm", guest, target)["head"] == group.head, "no baseline authentication")
    group.call("retirement", target, guest, "1", fail=True)
    # This non-voting guest misses the removal decision; keep *its own*
    # previous files in place. No key is copied, modified or impersonated.
    expires = group.nodes[guest]["credential"]["expiry_unix"]
    group.stop(guest)
    if warm:
        old_flow = warm_pair(stack, lab, guest, target)
        other_flow = warm_pair(stack, lab, source, target)
    else:
        stop(lab.procs[guest])
    change = group.call("draft", left, "retire", guest)
    path = group.file(change)
    digest = group.call("review", left, path)["digest"]
    group.call("approve", old, path, digest, fail=True)
    if follow:
        initial = group.dropped(target)
        ready = threading.Event()
        pool = stack.enter_context(ThreadPoolExecutor(max_workers=1))
        watcher = pool.submit(group.follow_next, target, ready)
        check(ready.wait(5), "local watcher not ready")
        began = time.monotonic()
    group.approve(left, change)
    if follow:
        head, allowed, applied = watcher.result(timeout=25)
        print("TUN from approval workflow start to receiver filter readback_ms",
              round((applied-began)*1000), flush=True)
    else:
        if warm:
            # The guest has stopped consuming control updates but is
            # still online. Check before the separate filter installation.
            old_flow(b"b")
            other_flow(b"b")
            initial = group.dropped(target)
        head, allowed = group.update_overlay_filter(target)
    check(head == group.head and lab.ip[guest] not in allowed, "removed client still allowed")
    if warm:
        old_flow(b"c", blocked=True)
        other_flow(b"c")
        delta = group.dropped(target) - initial
        check(delta > 0, "old flow did not hit the overlay filter")
        label = "receiver followed removal" if follow else "existing flow survived signed removal"
        print("TUN", label, "blocked by target, unrelated flow continued, drops", delta, flush=True)
        stop(lab.procs[guest])
    group.converged(future, 40)
    check(not group.caught_up(guest), "isolated guest received a later decision")
    print("TUN-only majority, owner handoff, new member, catch-up, demotion and retirement",
          group.head["version"], group.head["digest"][:12], flush=True)

    for n in (old, left, right, incoming, pub):
        group.stop(n)
        stop(lab.procs[n])
    # Reload the remaining publisher under the retirement decision.
    group.stop(spare)
    stop(lab.procs[spare])
    publish(spare, [relay])
    group.start(spare)
    hop = "PublicServer_" + relay
    for phase, restart in (("TUN after management loss", None), ("TUN cold target", target),
                           ("TUN cold source", source)):
        started = time.monotonic()
        timeout = 180 if SLOW_TCG else 45
        deadline = started + timeout
        if restart:
            group.stop(restart)
            stop(lab.procs[restart])
            join(restart, [relay])
        proof(hop, max(1, deadline - time.monotonic()))
        result = lab.verify(phase, hop, max(1, deadline - time.monotonic()))
        elapsed = time.monotonic()-started
        check(elapsed <= timeout and result["request_id"], "TUN recovery too slow")
        if SLOW_TCG and elapsed > 45:
            print("TUN recovery latency is descriptive under QEMU TCG", flush=True)
        print(phase, "elapsed_ms", round(elapsed * 1000), flush=True)

    # Deliberately retain the old key. Test what the surviving participants
    # actually see, independent of the retired control daemon's own refusal.
    # The time window is evidence of absence, never proof of global revocation.
    lab.start(guest, [relay], auto=False, credential=keys[guest])
    check(lab.procs[guest].poll() is None, "old client not running")
    samples, visible, timings, returns = {}, 0, [], []
    seen_by = {n: 0 for n in (spare, source, target)}
    before_expiry = time.time() < expires
    expected_grant_expiry = min(expires, group.plan["expires_unix"])
    def retired_sample():
        report = group.call("retirement", target, guest, "1")
        check(report["head"] == group.head and not report["revocation_proven"] and
              report["last_grant_expires_unix"] == expected_grant_expiry
              and lab.ip[guest] not in json.dumps(report),
              f"incorrect retirement evidence expected_until={expected_grant_expiry} "
              f"actual_until={report.get('last_grant_expires_unix')} "
              f"head_match={report.get('head') == group.head} "
              f"address_exposed={lab.ip[guest] in json.dumps(report)}")
        return report

    def refused(filtered=False):
        # Check for absence of an authenticated reply, not merely a mismatch
        # between two otherwise authenticated, different roster versions.
        peer = target if filtered else source
        result = subprocess.run([*group.prefix(guest), group.tool, "confirm", group.root / guest, peer],
                                capture_output=True, timeout=8)
        check(result.returncode and not result.stdout and b"no authenticated peer confirmation" in result.stderr,
              "retired guest could still authenticate or observer failed")

    # Keep the control cadence independent of the observer's RPC calls.
    done = threading.Event()
    failures = []

    def continuous_reads():
        try:
            while not done.is_set():
                began = time.monotonic()
                item = lab.query()
                completed = time.monotonic()
                check(item.get("hostname") and item["request_id"] not in samples, "unrelated read failed or repeated")
                samples[item["request_id"]] = item["sampled_at"]
                timings.append(completed-began)
                returns.append(completed)
                done.wait(.2)
        except Exception as error:
            failures.append(error)

    worker = threading.Thread(target=continuous_reads)
    worker.start()
    initial_drops = group.dropped(target)
    start = time.monotonic()
    observations = 0
    try:
        while time.monotonic()-start < 15 or observations < 20:
            check(lab.procs[guest].poll() is None and lab.path_ready(hop), "lost comparison path")
            present = [n for n in seen_by if any(p["ipv4"] == lab.ip[guest] for p in lab.ask(n, "peer"))]
            observations += 1
            visible += int(bool(present))
            for n in present:
                seen_by[n] += 1
            if seen_by[target] == 1 and target in present:
                refused()
                check(retired_sample()["finding"] in ("previous_address_visible", "retired_key_visible"),
                      "retirement check did not flag residual visibility")
                refused(filtered=True)
                check(group.call("confirm", source, target)["head"] == group.head, "unrelated identity rejected")
            time.sleep(.2)
    finally:
        done.set()
        worker.join(timeout=20)
    if failures:
        raise failures[0]
    check(not worker.is_alive() and len(samples)>=20, "incomplete control stream")
    for filename in ("go.jsonl", "rust.jsonl"):
        rows = [json.loads(line) for line in (d / filename).read_text().splitlines()]
        rows = [r for r in rows if r["request_id"] in samples]
        check(len(rows) == len(samples) and {r["request_id"]: r["sampled_at"] for r in rows} == samples,
              "missing or duplicate control request")
    p95 = sorted(timings)[math.ceil(len(timings)*.95)-1]
    gap = max(b-a for a, b in zip(returns, returns[1:]))
    print("TUN cold retired client, visible samples", visible, "of", observations, "per survivor", list(seen_by.values()),
          "before expiry", before_expiry, "control", len(samples),
          "p95_ms", round(p95*1000), "max_gap_ms", round(gap*1000), "last", list(samples)[-1], flush=True)
    check(before_expiry, "retirement observation started after the guest grant expired")
    if os.environ.get("CP_LAB_TCG") == "1":
        print("TUN control latency is descriptive under QEMU TCG", flush=True)
    else:
        check(p95 <= .6 and gap <= 1.25, "control budget exceeded")
    refused()
    group.call("confirm", source, target)
    drops = group.dropped(target) - initial_drops
    print("retired-address packets blocked on target", drops, flush=True)
    check(not seen_by[target] or drops > 0, "missing input filtering evidence")
    print("stale control identity not confirmed; immediate transport withdrawal", not visible, flush=True)
    while time.time() < expires+2:
        check(lab.path_ready(hop), "independent route lost during expiry")
        time.sleep(1)
    lab.start(guest, [relay], auto=False, credential=keys[guest])
    late = 0
    for _ in range(20):
        late += int(any(any(p["ipv4"] == lab.ip[guest] for p in lab.ask(n, "peer")) for n in seen_by))
        time.sleep(.25)
    refused()
    report = retired_sample()
    check(report["previous_grant_expired"] and report["finding"] == "not_observed",
          "wrong post-expiry finding")
    lab.verify("TUN after guest expiry", hop, 30)
    print("retired guest sightings after expiry and restart", late, flush=True)
    check(late == 0, "expired credential still visible")


if __name__ == "__main__":
    check(os.uname().sysname == "Linux" and os.geteuid() == 0, "requires dedicated Linux test VM")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="cp-tun-network-") as root, ExitStack() as stack:
        check(sys.argv[1:] in ([], ["--warm"], ["--follow"]), "expected --warm or --follow")
        warm = len(sys.argv) > 1
        check(not warm or hasattr(os, "setns"), "warm flow check requires Python 3.12 or newer")
        trial(stack, Path(root), warm, "--follow" in sys.argv)
