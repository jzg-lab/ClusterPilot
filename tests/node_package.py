"""Black-box acceptance of a public bundle or an upgrade between two signed releases.

Only execute in a disposable test environment. The default mode uses
loopback and unprivileged ports. Linux modes use private network namespaces
without a default route. No traffic is sent to production machines.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import ExitStack


def check(flag, message):
    if not flag:
        raise AssertionError(message)


def output(label, **values):
    print(json.dumps(dict(step=label, **values), sort_keys=True), flush=True)


def command(args, fail=False, timeout=100):
    p = subprocess.run(args, stdin=subprocess.DEVNULL, capture_output=True, timeout=timeout,
                       env={"PATH": "/usr/sbin:/usr/bin:/sbin:/bin", "LANG": "C"})
    if p.returncode:
        message = p.stderr.decode(errors="replace")[:240].strip()
        if fail:
            check(not p.stdout, "unexpected data on failure")
            return message
        raise RuntimeError(message or "command failed")
    check(not fail, "expected rejection")
    return p.stdout


def ip(*args):
    return command(["ip", *args])


def isolated(stack, name, address, switch):
    ip("netns", "add", name)
    stack.callback(ip, "netns", "del", name)
    ip("-n", name, "link", "set", "lo", "up")
    ip("-n", switch, "link", "add", name, "type", "veth", "peer", "name", "dev0", "netns", name)
    ip("-n", switch, "link", "set", name, "master", "uplink")
    ip("-n", switch, "link", "set", name, "up")
    ip("-n", name, "addr", "add", address + "/24", "dev", "dev0")
    ip("-n", name, "link", "set", "dev0", "up")
    check(not ip("-n", name, "route", "show", "default"), "unexpected default route")
    return ["ip", "netns", "exec", name]


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_for(label, operation, seconds=35):
    end = time.monotonic() + seconds
    reason = ""
    while time.monotonic() < end:
        try:
            value = operation()
            if value:
                return value
        except RuntimeError as e:
            reason = str(e)
        time.sleep(.35)
    raise AssertionError(label + " did not recover. " + reason)


class Node:
    def __init__(self, root, name, prefix, index, mode, first, pin):
        self.root = root / name
        self.name = name
        self.prefix = prefix
        self.exe = self.root / "cpilot"
        self.site = "site-" + name
        self.ip = "10.213.54." + str(index)
        self.port = 17800 + index * 400
        self.opts = ["port=" + str(self.port)]
        if mode != "userspace":
            self.opts.append(mode)
        self.install(first, pin)
        check(self.cp("doctor")["bundle_verified"], "unverified install")

    def install(self, package, pin):
        return json.loads(command([*self.prefix, package / "cpilot", "install", self.root, pin]))

    def cp(self, *args, fail=False):
        data = command([*self.prefix, self.exe, *args], fail)
        return data if fail else json.loads(data)

    def cleanup(self):
        if self.exe.exists():
            self.cp("stop")

    def start(self):
        check(self.cp("start")["state"] == "ready_local", "not locally ready")

    def join(self, netpin, issuer, root):
        req = self.cp("join", netpin, self.name, self.site, self.ip, *self.opts)
        check(self.cp("status")["state"] == "pending_approval", "premature membership")
        file = root / ("accepted-" + self.name + "-" + secrets.token_hex(3))
        check("fingerprint" in issuer.cp("approve", req["request"], "wrong", file, fail=True),
              "wrong fingerprint not rejected")
        review = issuer.cp("inspect", req["request"], req["fingerprint"])
        check(review["state"] == "review" and review["address"] == self.ip and
              review["device"] == self.name and not review["paired"], "wrong review")
        actual = issuer.cp("approve", req["request"], req["fingerprint"], file)
        check(actual["outcome"] == "committed", "admission not committed")
        again = issuer.cp("approve", req["request"], req["fingerprint"], str(file) + "-retry")
        check(again["outcome"] == "already_committed" and again["head"] == actual["head"], "duplicate")
        self.cp("accept", file, "wrong", fail=True)
        check(self.cp("status")["state"] == "pending_approval", "untrusted result installed")
        self.cp("accept", file, actual["head"])
        output("approved", name=self.name, address=self.ip, request=req["fingerprint"][:16],
               head=actual["head"][:16])
        self.start()
        wait_for("full join", lambda: self.cp("confirm", issuer.name))
        result = wait_for("two-ended identity", lambda: issuer.cp("verify", self.name))
        check(result["state"] == "connected" and not result["service_verified"], "incorrect reachability")
        return result

    def sample(self, other):
        r = self.cp("sample", other.name)
        other_receipt = json.loads((other.root / "device/network/last-sample-received.json").read_text())
        local = json.loads((self.root / "device/network/last-sample-sent.json").read_text())
        check(other_receipt == local == r and r["synthetic_only"], "sample receipts did not match")
        return r["request_id"]

    def diagnostic(self):
        status = self.cp("status")
        cli = self.root / "current" / "easytier-cli"
        view = json.loads(command([*self.prefix, cli, "-p", "127.0.0.1:"+str(self.port+1),
                                   "-o", "json", "peer"]))
        return dict(state=status["state"], version=status["membership"]["head"]["version"],
                    peers=[dict(address=v["ipv4"], via=v["cost"], peer=v["id"]) for v in view])


class Lab:
    def __init__(self, stack, root, args):
        self.stack, self.root, self.args = stack, root, args
        self.tag = "cp" + secrets.token_hex(3)
        self.owner = root / "owner"
        self.switch = self.tag + "sw"
        self.mode = args.mode
        self.index = 0
        if self.mode != "loopback":
            check(sys.platform == "linux" and os.geteuid() == 0, "network namespaces require root on Linux")
            ip("netns", "add", self.switch)
            stack.callback(ip, "netns", "del", self.switch)
            ip("-n", self.switch, "link", "add", "uplink", "type", "bridge")
            ip("-n", self.switch, "link", "set", "uplink", "up")
        self.first = self.node()
        endpoint = "127.0.0.1:" + str(free_port()) if self.mode == "loopback" else "192.168.86.1:21110"
        n = self.first
        init = ["create", self.tag, n.name, n.site, n.ip, endpoint, self.owner, *n.opts]
        first = n.cp(*init)
        self.netpin = first["network_pin"]
        n.cp(*init, fail=True)
        n.install(args.first, args.pin)
        check(n.cp("status")["membership"]["head"]["digest"] == first["head"], "repeat install changed identity")
        n.start()
        output("first created", platform=n.cp("status")["platform"], mode=self.mode, network=self.tag)

    def node(self):
        self.index += 1
        name = self.tag + str(self.index)
        address = "192.168.86." + str(self.index)
        prefix = [] if self.mode == "loopback" else isolated(self.stack, name, address, self.switch)
        n = Node(self.root, name, prefix, self.index, self.mode, self.args.first, self.args.pin)
        self.stack.callback(n.cleanup)
        return n


def service_definition(lab, n):
    path = lab.root / "service"
    result = n.cp("service-file", path)
    n.cp("service-file", path, fail=True)
    check(not result["registered"], "unexpected registration")
    name = result["service_name"]
    path = path.rename(lab.root / name)
    definition = path.read_text()
    check(str(n.exe) in definition and "publisher.key" not in definition and "ET_" not in definition,
          "invalid service definition")
    if sys.platform == "darwin":
        command(["plutil", "-lint", path])
    if lab.args.systemd:
        check(lab.mode != "loopback" and sys.platform == "linux", "run systemd only in a test namespace")
        command(["systemd-analyze", "verify", path])
        check(f'ExecStart="{n.exe}" run' in definition, "wrong supervised command")
        n.cp("stop")
        # Transient equivalent. Never write a boot entry or reload host units.
        properties = ["--property=" + line for line in definition.split("[Service]")[1].split("[Install]")[0].splitlines()
                      if line and not line.startswith("ExecStart=")]
        command(["systemd-run", "--collect", "--unit=" + name, "--property=RuntimeMaxSec=240",
                 "--property=NetworkNamespacePath=/run/netns/" + n.name, *properties, n.exe, "run"])
        try:
            wait_for("systemd service", lambda: n.cp("status")["state"] == "ready_local")
            wait_for("systemd peer", lambda: n.cp("verify", lab.first.name))
            command(["systemctl", "restart", name])
            wait_for("restarted", lambda: n.cp("status")["state"] == "ready_local")
            wait_for("restarted peer", lambda: n.cp("verify", lab.first.name))
            output("systemd transient restart", request=n.sample(lab.first))
        finally:
            command(["systemctl", "stop", name])
        n.start()
        wait_for("resumed", lambda: n.cp("verify", lab.first.name))


def interrupted_upgrade(lab, n):
    previous = os.readlink(n.root / "current")
    before = n.cp("status")
    process = subprocess.Popen([*n.prefix, n.exe, "upgrade", lab.args.upgrade],
                               stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        deadline = time.monotonic() + 25
        while os.readlink(n.root / "current") == previous and time.monotonic() < deadline:
            check(process.poll() is None, "installer finished before interruption")
            time.sleep(.005)
        check(os.readlink(n.root / "current") != previous, "no partial switch")
        process.kill()
    finally:
        if process.poll() is None:
            process.kill()
        process.wait(timeout=5)
    # Do not invoke any command that could repair the link during this wait.
    wait_for("automatic link recovery", lambda: os.readlink(n.root / "current") == previous)
    wait_for("restored service", lambda: n.cp("status")["state"] == "ready_local")
    wait_for("peer after interruption", lambda: n.cp("verify", lab.first.name))
    after = n.cp("status")
    check(before["release"] == after["release"] and before["membership"]["head"] == after["membership"]["head"],
          "interrupted switch committed")
    output("interrupted upgrade recovered", release=after["release"], request=n.sample(lab.first))


def failed_health(lab, n):
    """Reserve the test RPC port only between stopping the old copy and reverting."""
    if lab.mode == "loopback":
        return
    before = n.cp("status")
    hold = """
import os, socket, sys, time
link, previous, port = sys.argv[1:]
end = time.monotonic()+45
with socket.socket() as s:
    while time.monotonic() < end:
        if os.readlink(link) != previous:
            try:
                s.bind(('127.0.0.1', int(port)))
                s.listen()
                break
            except OSError:
                pass
        time.sleep(.005)
    else:
        sys.exit(1)
    while os.readlink(link) != previous and time.monotonic() < end:
        time.sleep(.005)
"""
    link = n.root / "current"
    with subprocess.Popen([*n.prefix, sys.executable, "-B", "-c", hold, link, os.readlink(link), str(n.port+1)],
                          stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL) as conflict:
        message = n.cp("upgrade", lab.args.upgrade, fail=True)
        check(conflict.wait(timeout=8) == 0, "no port conflict")
        check("restored previous release" in message, "health failure did not roll back: " + message)
    after = n.cp("doctor")
    check(before["release"] == after["release"] and before["membership"]["head"] == after["membership"]["head"],
          "identity changed during health failure")
    wait_for("peer after failed upgrade", lambda: n.cp("verify", lab.first.name))
    output("failed health restored", release=after["release"], request=n.sample(lab.first))


def smoke(lab):
    """Reproduce the public quick start on one host, without a previous release."""
    first, second = lab.first, lab.node()
    second.site = first.site
    try:
        forward = second.join(lab.netpin, first, lab.root)
        reverse = wait_for("reverse verification", lambda: second.cp("verify", first.name))
    except (AssertionError, RuntimeError, subprocess.TimeoutExpired):
        for node in (first, second):
            try:
                state = node.cp("status")
                view = node.cp("discovery")
                output("connection incomplete", name=node.name, state=state["state"],
                       version=state["membership"]["head"]["version"],
                       contacts=len(view["contact_sessions"]), routes=len(view["member_routes"]))
            except (RuntimeError, KeyError, TypeError, subprocess.TimeoutExpired):
                output("observation unavailable", name=node.name)
        raise
    for result in (forward, reverse):
        check(result["state"] == "connected" and result["both_credentials_observed"],
              "handshake was not verified")
        check(not result["service_verified"], "connection granted service access")
    check(forward["head"] == reverse["head"] and forward["via"] == reverse["via"],
          "peers disagree on membership or route")
    check("not authorized" in second.cp("sample", first.name, fail=True),
          "initial sample did not return a refusal")
    first.cp("allow-sample", second.name, "60")
    try:
        request = second.sample(first)
    finally:
        first.cp("allow-sample", second.name, "0")
    check("not authorized" in second.cp("sample", first.name, fail=True),
          "sample was still authorized after withdrawal")
    check(second.cp("sample-status")["last_attempt"]["outcome"] == "denied",
          "withdrawal did not produce an explicit refusal")
    output("verified both peers and withdrew sample", path=forward["via"], request=request,
           version=forward["head"]["version"], release=first.cp("doctor")["release"])
    for node in (second, first):
        node.cp("stop")
        node.cp("uninstall", "keep-state")
        check(not node.exe.exists(), "uninstall did not remove binaries")


def lifecycle(lab):
    root, args = lab.root, lab.args
    a, b = lab.first, lab.node()
    proof = b.join(lab.netpin, a, root)
    check(proof["both_credentials_observed"], "missing handshake proof")
    check("not authorized" in b.cp("sample", a.name, fail=True), "missing initial refusal")
    a.cp("allow-sample", b.name, "600")
    request = b.sample(a)
    output("joined", path=proof["via"], request=request, version=proof["head"]["version"])
    service_definition(lab, b)
    interrupted_upgrade(lab, b)
    failed_health(lab, b)
    for n in (b, a):
        n.cp("restart")
        new = wait_for("fresh read after restart", lambda: b.sample(a))
        check(new != request, "stale sample")
        request = new
        output("restart", who=n.name, request=new)
    before = a.cp("status")["membership"]["head"]
    a.cp("managers", lab.owner, a.name, b.name)
    wait_for("promotion", lambda: b.cp("status")["membership"]["required"] == 2)
    a.cp("managers", lab.owner, a.name)
    wait_for("demotion", lambda: b.cp("status")["membership"]["managers"] == [a.name])
    b.cp("renew", fail=True)
    output("promoted and demoted", before=before["version"], after=a.cp("status")["membership"]["head"]["version"])
    move_peer(lab, a, b)
    a.cp("allow-sample", b.name, "1")
    time.sleep(1.1)
    check("not authorized" in b.cp("sample", a.name, fail=True), "expired grant continued")
    a.cp("allow-sample", b.name, "120")
    a.cp("allow-sample", b.name, "0")
    check("not authorized" in b.cp("sample", a.name, fail=True), "grant was not withdrawn")
    unchanged = b.cp("status")["membership"]["head"]
    bad = root / "tampered"
    shutil.copytree(args.upgrade, bad)
    with (bad / "GUIDE.txt").open("ab") as f:
        f.write(b"not signed")
    check("invalid release" in b.cp("upgrade", bad, fail=True), "unverified contents")
    initial = b.cp("status")["release"]
    upgraded = b.cp("upgrade", args.upgrade)
    check(upgraded["switched"] and upgraded["release"] > initial, "no version switch")
    wait_for("upgrade", lambda: b.cp("confirm", a.name))
    check(b.cp("status")["membership"]["head"] == unchanged, "upgrade changed identity")
    check(b.cp("rollback")["release"] == initial, "rollback failed")
    wait_for("rollback", lambda: b.cp("confirm", a.name))
    check("not authorized" in b.cp("sample", a.name, fail=True), "grant resurfaced")
    b.cp("upgrade", args.upgrade)
    b.cp("stop")
    (b.root / "current" / "GUIDE.txt").write_text("damaged")
    b.cp("doctor", fail=True)
    b.cp("repair", args.upgrade)
    check(b.cp("doctor")["bundle_verified"], "repair failed")
    b.start()
    wait_for("post-repair", lambda: b.cp("confirm", a.name))
    a.cp("allow-sample", b.name, "120")
    request = b.sample(a)
    output("verified upgrade rollback repair", old=initial, new=upgraded["release"], request=request)
    b.cp("stop")
    removed = a.cp("retire", b.name)
    check(removed["outcome"] == "committed" and not removed["revocation_proven"], "false revocation evidence")
    wait_for("runtime", lambda: a.cp("publications")["all_metadata_match"])
    b.start()
    b.cp("sample", a.name, fail=True)
    check(json.loads((a.root / "device/network/last-sample-received.json").read_text())["request_id"] == request,
          "new sample after removal")
    current = a.cp("export", root / "after")
    b.cp("import", current["history"], current["head"])
    b.cp("stop")
    b.cp("rollback")
    check(b.cp("status")["state"] == "retired", "rollback restored a revoked membership")
    b.cp("uninstall", "keep-state")
    check(not b.exe.exists(), "uninstall did not remove binaries")
    b.install(args.first, args.pin)
    check(b.cp("status")["state"] == "retired", "reinstall restored revoked identity")
    b.cp("uninstall", "keep-state")
    # A repair kept the old identity. A replacement must use a new private
    # directory, new keys and the next incarnation even if its name is reused.
    replacement = Node(root, b.name + "-new", b.prefix, 6, lab.mode, args.upgrade, args.pin)
    lab.stack.callback(replacement.cleanup)
    replacement.name = b.name
    replacement.opts.append("generation=2")
    proof = replacement.join(lab.netpin, a, root)
    check(proof["incarnation"] == 2, "wrong new incarnation")
    check("not authorized" in replacement.cp("sample", a.name, fail=True), "old permission transferred")
    a.cp("allow-sample", b.name, "30")
    output("replacement identity", version=proof["head"]["version"], request=replacement.sample(a))
    replacement.cp("stop")
    replacement.cp("uninstall", "keep-state")
    a.cp("stop")
    a.cp("uninstall", "keep-state")
    output("offline removal, rollback, reinstall and uninstall", version=removed["head"]["version"])


def move_peer(lab, a, b):
    b.cp("stop")
    a.cp("move", b.name, "10.213.55.23", fail=True)
    moved = a.cp("move", b.name, "10.213.54.23")
    directory = a.cp("export", lab.root / "moved")
    b.cp("import", directory["history"], directory["head"])
    b.cp("adopt-address", "wrong", fail=True)
    check(b.cp("adopt-address", directory["head"])["address"] == "10.213.54.23", "wrong address")
    b.start()
    proof = wait_for("address update", lambda: a.cp("verify", b.name))
    check(proof["incarnation"] == 1 and proof["head"] == moved["head"], "identity lost on move")
    output("moved", head=directory["head"][:16], request=b.sample(a))


class Control:
    """Run independent requests during changes. Record all errors, never retry a failed sample."""
    def __init__(self, source, target):
        self.source, self.target = source, target
        self.done = threading.Event()
        self.outcomes = []
        self.worker = threading.Thread(target=self.read, daemon=True)

    def read(self):
        while not self.done.is_set():
            start = time.monotonic()
            try:
                request = self.source.sample(self.target)
                result = (request, "")
            except Exception as e:
                result = ("", str(e)[:150])
            self.outcomes.append((start, time.monotonic(), *result))
            self.done.wait(.15)

    def __enter__(self):
        self.worker.start()
        wait_for("control baseline", lambda: len(self.outcomes) >= 4)
        return self

    def __exit__(self, exc_type, value, trace):
        self.done.set()
        self.worker.join(timeout=30)
        check(not self.worker.is_alive(), "worker still running")
        good = [(start, end, request) for start, end, request, e in self.outcomes if not e]
        errors = [error for _, _, _, error in self.outcomes if error]
        check(len(good) >= 2, "too few good samples")
        p95 = sorted(1000 * (b-a) for a, b, _ in good)[math.ceil(.95 * len(good))-1]
        gap = max(1000*(two[1]-one[1]) for one, two in zip(good, good[1:]))
        output("independent requests", total=len(self.outcomes), failed=len(errors), reason=errors[:2],
               p95_ms=round(p95), max_gap_ms=round(gap), request=good[-1][2])
        if exc_type is None:
            check(len(set(row[2] for row in good)) == len(good), "duplicate control requests")
            check(not errors and p95 < 600 and gap < 1250, "independent flow missed budget")


def independent_relay(lab):
    """Only a separate network identity and a listener in the isolated switch."""
    name = lab.tag + "d"
    prefix = isolated(lab.stack, name, "192.168.86.91", lab.switch)
    contact = dict(id=name, domain="transit", endpoint="192.168.86.91:21093", relay_only=True)
    args = [*prefix, lab.args.first / "easytier-core", "--network-name", "relay-" + lab.tag,
            "--hostname", name, "--no-tun", "--secure-mode", "true", "--private-mode", "false",
            "--disable-upnp", "--disable-p2p", "--disable-udp-hole-punching", "--disable-tcp-hole-punching",
            "--disable-ipv6", "--stun-servers", "--stun-servers-v6", "--accept-dns", "false",
            "--rpc-portal", "127.0.0.1:17223", "--listeners", "tcp://" + contact["endpoint"],
            "--relay-network-whitelist", lab.tag, "--foreign-relay-bps-limit", "1048576"]
    p = subprocess.Popen(args, cwd=lab.root, env={"PATH": "/usr/sbin:/usr/bin:/sbin:/bin",
                         "ET_NETWORK_SECRET": secrets.token_hex(32), "TOKIO_WORKER_THREADS": "2"},
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL)

    def cleanup():
        p.terminate()
        try:
            p.wait(timeout=5)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait(timeout=5)
    lab.stack.callback(cleanup)

    def pure():
        check(p.poll() is None, "independent relay not running")
        data = command([*prefix, lab.args.first / "easytier-cli", "-p", "127.0.0.1:17223",
                        "-o", "json", "credential", "list"])
        return json.loads(data)["credentials"] == []
    wait_for("relay", pure)
    return contact, pure, cleanup


def routes(lab):
    """A pair of ordinary members can opt into direct transport locally."""
    check(lab.mode == "tun", "route test uses isolated Linux TUNs")
    a, source, target = lab.first, lab.node(), lab.node()
    for n in source, target:
        n.join(lab.netpin, a, lab.root)
    target.cp("allow-sample", source.name, "600")
    current = wait_for("relayed baseline", lambda: source.sample(target))

    def set_direct(on):
        nonlocal current
        for i, n in enumerate([source, target], 2):
            n.cp("stop")
            n.cp("listener", "0.0.0.0:21100", fail=True)
            n.cp("listener", f"192.168.86.{i}:21100" if on else "off")
            n.start()
        start = time.monotonic()
        via = "direct" if on else a.name
        wait_for(via, lambda: source.cp("verify", target.name)["via"] == via, 50)
        request = source.sample(target)
        check(current != request, "no fresh request")
        output("ordinary members", via=via, elapsed_ms=round(1000*(time.monotonic()-start)), request=request)
        current = request
    set_direct(True)
    set_direct(False)
    a.cp("stop")
    source.cp("verify", target.name, fail=True)
    source.cp("sample", target.name, fail=True)
    history = source.cp("sample-status")
    check(history["historical_only"] and history["last_attempt"]["outcome"]=="unconfirmed" and
          history["last_attempt"]["request_id"] != current and history["last_success"]["request_id"]==current,
          "outage obscured or history overwritten")
    check(json.loads((source.root/"device/network/last-sample-sent.json").read_bytes())["request_id"]
          == current, "last success replaced during blackout")
    output("unreachable", last_success=current, failed=history["last_attempt"]["request_id"])
    a.start()
    set_direct(True)
    target.cp("allow-sample",source.name,"0")
    source.cp("sample",target.name,fail=True)
    history=source.cp("sample-status")
    check(history["last_attempt"]["outcome"]=="denied" and history["last_success"]["request_id"]==current,
          "denial overwrote successful history")


def discovery(lab):
    """Only the pure relay is up at first. No identities are accepted on discovery alone."""
    check(lab.mode=="tun","requires isolated Linux namespaces")
    a,leaf = lab.first, lab.node()
    leaf.join(lab.netpin,a,lab.root)
    relay, pure, _ = independent_relay(lab)
    contacts = lab.root/"contacts.json"
    contacts.write_text(json.dumps([relay]))
    changed = a.cp("contacts",contacts)
    wait_for("signed contact",lambda:leaf.cp("status")["membership"]["head"]==changed["head"])
    wait_for("before partition", lambda:leaf.cp("verify",a.name)["via"]==relay["id"])
    a.cp("allow-sample",leaf.name,"180")
    leaf.cp("stop")
    a.cp("stop")
    leaf.start()
    seen=set()
    def stranded():
        view = leaf.cp("discovery")
        key=(tuple(view["member_routes"]),tuple(view["contact_sessions"]))
        if key not in seen:
            output("discovery", members=key[0], contacts=key[1], local=leaf.diagnostic())
            seen.add(key)
        return view if not view["member_routes"] else None
    view = wait_for("member isolated",stranded,30)
    check(not view["identity_verified"] and pure(),"discovery is not proof")
    leaf.cp("verify",a.name,fail=True)
    def attempts():
        return [v for v in map(json.loads,(leaf.root/"events.jsonl").read_text().splitlines())
                if v["action"]=="retry_discovery"]
    wait_for("bounded recovery",lambda: len(attempts())==1,42)
    a.start()
    wait_for("peer returned", lambda:leaf.cp("verify",a.name)["via"]==relay["id"],45)
    check(len(attempts())==1 and pure(), "restarted a connected member")
    output("recovered discovery", request=leaf.sample(a), retries=len(attempts()))


def failover(lab):
    """Multiple managers and a separate approved publisher, then two failures."""
    check(lab.mode == "tun", "failover uses isolated Linux TUNs")
    a = lab.first
    source, target, spare, replacement = (lab.node() for _ in range(4))
    for n in (source, target, spare, replacement):
        n.join(lab.netpin, a, lab.root)
    relay, pure, _ = independent_relay(lab)
    managers = [a.name, source.name, target.name]
    a.cp("managers", lab.owner, *managers)
    wait_for("three managers", lambda: all(n.cp("status")["membership"]["managers"] == managers
                                            for n in (source, target, spare)))
    approved = a.cp("publishers", lab.owner, a.name, spare.name)
    wait_for("owner approved alternate", lambda: spare.cp("status")["membership"]["head"] == approved["head"])
    # The fixture stands in for the owner's dedicated provisioning path.
    # No secret in the test report, command line, enrollment or service RPC.
    with (a.root / "device/publisher.key").open("rb") as credential:
        r = subprocess.run([*spare.prefix, spare.exe, "provision-publisher", approved["head"]["digest"]],
                           stdin=credential, capture_output=True, timeout=15)
        check(r.returncode == 0, "alternate provisioning failed")
    wait_for("both live publications", lambda: a.cp("publications")["all_metadata_match"])
    path = lab.root / "contacts.json"
    primary = dict(id=a.name, domain=a.site, endpoint="192.168.86.1:21110", relay_only=False)
    path.write_text(json.dumps([primary, relay]))
    change = a.cp("contacts", path)
    parties = (a, source, target, spare, replacement)
    wait_for("two contacts", lambda: all(n.cp("status")["membership"]["head"] == change["head"] for n in parties))
    wait_for("all acknowledgements", lambda: not a.cp("status")["membership"]["pending"])
    target.cp("allow-sample", source.name, "600")
    original = wait_for("new initial sample", lambda: source.sample(target))
    output("multi-manager baseline", version=change["head"]["version"], request=original)
    a.cp("stop")
    steps = [("loss of founder", None)]
    steps += [("target cold", target), ("source cold", source), ("publisher cold", spare)] * lab.args.repeats
    for phase, n in steps:
        start = time.monotonic()
        if n:
            n.cp("restart")
        sample_at = [10]
        def healthy():
            if time.monotonic()-start > sample_at[0]:
                sample_at[0]+=20
                output("delayed path", phase=phase, elapsed_ms=round(1000*(time.monotonic()-start)),
                       evidence={v.name:v.diagnostic() for v in (source,target,spare,replacement)})
            probe = source.cp("probe", target.name)
            return probe if probe["via"] == relay["id"] else None
        proof = wait_for(phase, healthy, 75)
        current = source.sample(target)
        check(current != original and proof["both_credentials_observed"] and pure(), "missing fresh reply")
        output(phase, elapsed_ms=int((time.monotonic() - start) * 1000), via=relay["id"], request=current)
        original = current
    # Move control while the original operator is still unreachable.
    target.cp("stop")
    source.cp("renew", fail=True)
    check(source.cp("status")["membership"]["head"] == change["head"], "minority changed membership")
    target.start()
    wait_for("majority restored", lambda: source.cp("verify", target.name))
    new = [source.name, target.name, replacement.name]
    changed = source.cp("managers", lab.owner, *new)
    check(changed["managers"] == new and changed["required"] == 2, "replacement was not committed")
    a.start()
    wait_for("old manager reconciled", lambda: a.cp("status")["membership"]["managers"] == new, 55)
    a.cp("renew", fail=True)
    output("old manager demoted after return", version=changed["head"]["version"])
    # Leave only the independent relay and the alternate publisher. Revoke
    # the first host while it is offline. The other two parties keep reading.
    reduced = replacement.cp("publishers", lab.owner, spare.name)
    wait_for("decommission old publisher", lambda: all(
        n.cp("status")["membership"]["head"] == reduced["head"] for n in parties))
    path.write_text(json.dumps([relay]))
    updated = replacement.cp("contacts", path)
    wait_for("relay only", lambda: all(
        n.cp("status")["membership"]["head"] == updated["head"] for n in parties))
    wait_for("publisher ready", lambda: replacement.cp("publications")["all_metadata_match"])
    wait_for("before exit", lambda: a.cp("verify", replacement.name))
    replacement.cp("allow-sample", a.name, "120")
    last = a.sample(replacement)
    wait_for("independent baseline", lambda: source.cp("verify", target.name))
    with Control(source, target):
        a.cp("stop")
        result = replacement.cp("retire", a.name)
        check(result["outcome"] == "committed" and not result["revocation_proven"], "unproven exit")
        wait_for("withdrawal applied", lambda: replacement.cp("publications")["all_metadata_match"])
        a.start()
        a.cp("sample", replacement.name, fail=True)
        replacement.cp("restart")
        wait_for("receiver restarted", lambda: replacement.cp("verify", spare.name))
        a.cp("sample", replacement.name, fail=True)
        check(json.loads((replacement.root/"device/network/last-sample-received.json").read_bytes())["request_id"]
              == last, "stale permissions restored")
        finding = replacement.cp("retirement", a.name, "1")
        output("retired while offline", version=result["head"]["version"],
               finding=finding["finding"], revocation_proven=finding["revocation_proven"])


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("first", type=Path)
    p.add_argument("upgrade", type=Path, nargs="?", help="second archive, omitted for --smoke")
    p.add_argument("pin")
    p.add_argument("--mode", choices=("loopback", "userspace", "tun"), default="loopback")
    scenarios = p.add_mutually_exclusive_group()
    scenarios.add_argument("--smoke", action="store_true", help="one archive, two temporary nodes")
    scenarios.add_argument("--failover", action="store_true")
    scenarios.add_argument("--routes", action="store_true")
    scenarios.add_argument("--discovery", action="store_true")
    p.add_argument("--repeats", type=int, choices=range(1,7), default=1)
    p.add_argument("--systemd", action="store_true")
    p.add_argument("--sha256", nargs="+", required=True, metavar="DIGEST",
                   help="supply one independently trusted SHA-256 digest per archive, in order")
    args = p.parse_args()
    if args.smoke:
        if args.upgrade or args.mode == "tun" or args.systemd or args.repeats != 1:
            p.error("--smoke takes a single archive and uses loopback or userspace mode")
        keys, run = ("first",), smoke
    else:
        if not args.upgrade:
            p.error("provide two archives, or use --smoke with a single archive")
        keys = ("first", "upgrade")
        run = discovery if args.discovery else routes if args.routes else failover if args.failover else lifecycle
    if len(args.sha256) != len(keys):
        p.error("supply exactly one SHA-256 digest per archive")
    with tempfile.TemporaryDirectory(prefix="cp-node-test-") as root, ExitStack() as stack:
        for key, checksum in zip(keys, args.sha256):
            archive = getattr(args, key).resolve()
            path = Path(root) / (key + "-pkg")
            path.mkdir(mode=0o700)
            # Extract the exact bytes just verified in a fresh directory.
            data = archive.read_bytes()
            check(hashlib.sha256(data).hexdigest() == checksum, "unexpected archive")
            (path / "bundle.tar.gz").write_bytes(data)
            command(["tar", "-xzf", path / "bundle.tar.gz", "-C", path])
            setattr(args, key, path / "clusterpilot-node")
        run(Lab(stack, Path(root), args))
    output("clean exit", mode=args.mode)


if __name__ == "__main__":
    main()
