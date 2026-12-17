"""Black-box acceptance of a public bundle or an upgrade between two signed releases.

Only execute in a disposable test environment. The default mode uses
loopback and unprivileged ports. Linux modes use private network namespaces
without a default route. No traffic is sent to production machines.
"""
import argparse
import base64
import hashlib
import json
import math
import os
from pathlib import Path
import secrets
import select
import shutil
import signal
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

    def native_filter(self):
        table, interface = self.native_filter_names()
        raw = command([*self.prefix, "nft", "-j", "list", "set", "inet", table, "peers"])
        result = json.loads(raw)
        rows = [v["set"] for v in result.get("nftables", []) if "set" in v]
        check(len(rows) == 1, "dedicated overlay allow set is missing or ambiguous")
        peers = {v["elem"]["val"] for v in rows[0].get("elem", [])}
        return table, interface, peers

    def native_interface_present(self):
        _, interface = self.native_filter_names()
        try:
            command([*self.prefix, "ip", "link", "show", "dev", interface])
            return True
        except RuntimeError as e:
            if "does not exist" in str(e).lower():
                return False
            raise

    def crash_supervisor(self, during_pause=None, renewal=None):
        # Select only processes in this disposable namespace. Pin each PID
        # while checking its executable and parent to avoid signalling a reused PID.
        check(self.prefix == ["ip", "netns", "exec", self.name], "expected an isolated node")
        root = self.root.resolve()
        binaries = {name: (root / "current" / name).resolve(strict=True)
                    for name in ("cpilot", "easytier-core", "clusterpilot-network")}
        with ExitStack() as stack:
            found = {}
            for pid in map(int, ip("netns", "pids", self.name).split()):
                entry = Path("/proc") / str(pid)
                try:
                    fd = os.pidfd_open(pid)
                    stack.callback(os.close, fd)
                    exe = (entry / "exe").resolve(strict=True)
                    if binaries.get(exe.name) != exe:
                        continue
                    argv = (entry / "cmdline").read_bytes().split(b"\0")
                    if exe.name == "cpilot" and (argv[1:2] != [b"run"] or
                                                  (entry / "cwd").resolve(strict=True) != root):
                        continue
                    role = exe.name
                    if role == "clusterpilot-network" and argv[1:2] != [b"serve"]:
                        if renewal is None or argv[1:-1] != renewal:
                            continue
                        role = "auto-renew"
                    parent = int((entry / "stat").read_text().rsplit(")", 1)[1].split()[1])
                except (FileNotFoundError, ProcessLookupError):
                    continue
                check(role not in found, "ambiguous process in test namespace")
                found[role] = (pid, parent, fd)
            expected = set(binaries)
            if renewal is not None:
                expected.add("auto-renew")
            check(found.keys() == expected, f"missing test processes: {expected - found.keys()}")
            supervisor, _, fd = found["cpilot"]
            check(all(found[name][1] == supervisor for name in expected - {"cpilot"}),
                  "test process not owned by supervisor")
            if during_pause is not None:
                signal.pidfd_send_signal(fd, signal.SIGSTOP)
                try:
                    during_pause()
                finally:
                    signal.pidfd_send_signal(fd, signal.SIGCONT)
                return
            signal.pidfd_send_signal(fd, signal.SIGKILL)
            for name, (_, _, handle) in found.items():
                poller = select.poll()
                poller.register(handle, select.POLLIN)
                check(poller.poll(3000), f"{name} survived supervisor crash")

    def assert_native_filter_stopped(self):
        table, interface = self.native_filter_names()
        missing_table = command([*self.prefix, "nft", "list", "table", "inet", table], fail=True)
        check("No such file or directory" in missing_table,
              "dedicated nftables filter remains after confirmed stop")
        missing_interface = command([*self.prefix, "ip", "link", "show", "dev", interface], fail=True)
        check("does not exist" in missing_interface.lower(),
              "native overlay interface remains after confirmed stop")

    def native_filter_stopped(self):
        table, interface = self.native_filter_names()
        try:
            command([*self.prefix, "nft", "list", "table", "inet", table])
            return False
        except RuntimeError as e:
            if "No such file or directory" not in str(e):
                raise
        try:
            command([*self.prefix, "ip", "link", "show", "dev", interface])
            return False
        except RuntimeError as e:
            if "does not exist" not in str(e).lower():
                raise
        return True

    def native_filter_names(self):
        config = json.loads((self.root / "device/config.json").read_text())
        instance = config.get("Instance")
        check(config.get("Native") is True and isinstance(instance, str) and instance,
              "node is not using its native Linux interface")
        digest = hashlib.sha256(instance.encode()).hexdigest()
        return "cp_node_" + digest[:16], "cp" + digest[:10]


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


def held_read(probe, source, target, operation, expected):
    """Delay only the test client's first frame on an authenticated EasyTier path."""
    ready, send, result = (source.root / ("held-" + name) for name in ("ready", "send", "result"))
    for path in (ready, send, result):
        path.unlink(missing_ok=True)
    request = base64.b64encode(secrets.token_bytes(32)).decode()
    env = dict(PATH="/usr/sbin:/usr/bin:/sbin:/bin", LANG="C", CP_SESSION_TEST=str(source.root),
               CP_SESSION_TARGET=target.name, CP_SESSION_REQUEST=request)
    args = [*source.prefix, probe, "--ignored", "--exact", "network::wire::tests::held_package_session"]
    proc = subprocess.Popen(args, env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    try:
        deadline = time.monotonic() + 8
        while not ready.exists() and proc.poll() is None and time.monotonic() < deadline:
            time.sleep(.01)
        check(ready.exists(), "no authenticated session from the package test client")
        start = time.monotonic()
        operation()
        send.touch()
        out, _ = proc.communicate(timeout=6)
        check(proc.returncode == 0 and result.is_file(),
              "inconclusive session test " + out.decode(errors="replace")[-350:])
        outcome = result.read_text()
        check(outcome == expected, f"expected {expected}, received {outcome}")
        record = json.loads((target.root / "device/network/last-sample-received.json").read_text())
        check((record["request_id"] == request) == (expected == "sample"), "unexpected target receipt")
        output("held session", outcome=outcome, request=request,
               elapsed_ms=round((time.monotonic() - start) * 1000))
        return record["request_id"]
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.communicate()


def stop_during_renewal(first, decision, due):
    """Observe an actual stalled vote without racing the operator lock."""
    check(first.prefix == ["ip", "netns", "exec", first.name], "expected isolated TUN manager")
    binary = (first.root / "current/clusterpilot-network").resolve(strict=True)
    root = first.root / "device/network"
    head = decision["head"]
    expected = [b"auto-renew", os.fsencode(root), str(head["version"]).encode(), head["digest"].encode()]

    def active():
        matches = []
        if time.time() < due:
            return False
        for pid in ip("netns", "pids", first.name).split():
            entry = Path("/proc") / pid.decode()
            try:
                if (entry / "exe").resolve(strict=True) == binary:
                    args = (entry / "cmdline").read_bytes().split(b"\0")[1:-1]
                    if args == expected:
                        matches.append(pid)
            except (FileNotFoundError, ProcessLookupError):
                continue
        check(len(matches) <= 1, "overlapping automatic renewal commands")
        return bool(matches)

    wait_for("scheduled minority vote", active, 390)
    start = time.monotonic()
    status = first.cp("status")
    check(status["state"] == "ready_local" and status["membership"]["head"] == head and
          status["automatic_renewal"]["state"] == "proposal_in_progress",
          "status blocked or misreported an active renewal")
    status_ms = round(1000 * (time.monotonic() - start))
    check("operation already in progress" in first.cp("renew", fail=True),
          "operator raced the active proposal")
    check(first.native_filter()[2] and active(), "vote ended before stop or filter lost its lease")
    start = time.monotonic()
    stopped = first.cp("stop")
    stop_ms = round(1000 * (time.monotonic() - start))
    check(not active() and not stopped["running"] and stopped["membership"]["head"] == head,
          "stop left a renewal behind or advanced a minority decision")
    first.assert_native_filter_stopped()
    output("stopped during minority vote", status_ms=status_ms, stop_ms=stop_ms,
           version=head["version"], filter_removed=True)
    # The timer is still due. If startup owns the maintenance lock when
    # the timer fires, the service defers to its next one-minute tick.
    first.start()
    wait_for("second scheduled minority vote", active, 85)
    first.crash_supervisor(renewal=expected)
    check(not active(), "renewal survived the supervisor")
    wait_for("supervisor child TUN removal", lambda: not first.native_interface_present())
    error = first.cp("stop", fail=True)
    check("exited without confirming shutdown" in error and
          "native overlay filter cleanup is unconfirmed" not in error,
          "unclean exit was not reported correctly")
    first.assert_native_filter_stopped()
    check(first.cp("status")["membership"]["head"] == head, "crashed minority changed membership")
    output("supervisor lost during minority vote", proposer_exited=True,
           version=head["version"], filter_removed=True)


def short_publication(lab, managers, lifetime):
    first, second, third = lab.first, lab.node(), lab.node()
    nodes = (first, second, third)
    for node in nodes[1:]:
        node.join(lab.netpin, first, lab.root)
    appointed = first.cp("managers", lab.owner, *(n.name for n in nodes[:managers]))
    wait_for("manager appointment", lambda: all(
        n.cp("status")["membership"]["head"] == appointed["head"] for n in nodes))
    # Use the package's real review + approval path to start inside the
    # renewal window. Never edit signed state, clocks or scheduler files.
    def engine(*args):
        op, *tail = args
        return json.loads(command([*first.prefix, first.root / "current/clusterpilot-network",
                                   op, first.root / "device/network", *tail]))
    before = engine("draft", "renew", str(int(time.time()) + lifetime))
    candidate = lab.root / "short-plan.json"
    candidate.write_text(json.dumps(before))
    digest = engine("review", candidate)["digest"]
    decision = engine("approve", candidate, digest)
    check(decision["outcome"] == "committed", "short decision failed")
    wait_for("short decision stored", lambda: all(
        n.cp("status")["membership"]["head"] == decision["head"] for n in nodes))
    return nodes, before, decision, engine


def publication_expiry(lab):
    """A minority cannot extend an offline grant, even across service restart."""
    nodes, plan, decision, engine = short_publication(lab, managers=2, lifetime=65)
    first, second, third = nodes
    second.cp("stop")
    wait_for("active minority and member", lambda: third.cp("verify", first.name))
    grant = first.cp("allow-sample", third.name, "600")
    expiry = plan["expires_unix"]
    check(grant["expires_unix"] == expiry, "local grant outlasted the publication")
    request = third.sample(first)
    check(time.time() < expiry, "no read before expiry")
    output("valid minority read", version=plan["version"], request=request,
           seconds_left=expiry - int(time.time()))
    first.cp("renew", fail=True)
    check(engine("plan") == plan, "minority extended its own expiry")
    wait_for("signed deadline", lambda: time.time() >= expiry, 70)
    third.cp("sample", first.name, fail=True)
    first.cp("allow-sample", third.name, "600", fail=True)
    for node in nodes:
        def expired():
            s = node.cp("status")
            check(s["membership"]["head"] == decision["head"], "unexpected decision at expiry")
            return (s["state"] == "expired" and s["publication_seconds_left"] == 0
                    and s["automatic_renewal"]["state"] == "publication_expired_manual_recovery"
                    and not s["renewal_due"])
        wait_for("expiry visible", expired, 10)
        if lab.mode == "tun":
            wait_for("expired interface and filter closed", node.native_filter_stopped, 10)
            node.assert_native_filter_stopped()
        node.cp("stop")
        node.cp("start", fail=True)
        check(expired() and not node.cp("status")["running"], "expired member restarted")
    last = json.loads((first.root / "device/network/last-sample-received.json").read_text())
    check(last["request_id"] == request and engine("plan") == plan,
          "old grant was used after expiry")
    output("expired decision stayed closed", version=plan["version"], members=len(nodes),
           head=decision["head"]["digest"][:16], request=request)


def scheduled_renewal(lab):
    """Real service timers and signatures, with an intentionally short initial decision."""
    nodes, before, decision, engine = short_publication(lab, managers=3, lifetime=1800)
    first, second, third = nodes
    digest = decision["head"]["digest"]
    for n in nodes[1:]:
        n.cp("stop")
    first.cp("restart")
    retry_file = first.root / "automatic-renewal.json"
    def retry():
        return json.loads(retry_file.read_text()) if retry_file.exists() else {}
    wait_for("service timer", lambda: retry().get("last_head") == digest)
    delay = retry()["retry_at_unix"] - int(time.time())
    check(-5 <= delay <= 300 and retry()["failures"] == 0, "unexpected initial delay")
    output("automatic renewal scheduled", window_seconds=1800, initial_delay_seconds=delay,
           head=digest[:16], version=before["version"])
    if lab.mode == "tun":
        scheduled = retry()
        stop_during_renewal(first, decision, scheduled["retry_at_unix"])
        after_stop = retry()
        check(after_stop["last_head"] == scheduled["last_head"] and not after_stop["failures"] and
              after_stop["last_attempt_unix"] == scheduled["last_attempt_unix"] and
              after_stop.get("last_failure") in (None, "maintenance_busy"),
              "service cancellation was counted as a failed vote")
        first.start()
    wait_for("minority backoff", lambda: retry().get("failures", 0) == 1, 390)
    failed = retry()
    check(failed["last_failure"] == "proposal_or_quorum_failed" and
          failed["retry_at_unix"] >= failed["last_attempt_unix"] + 60 and
          first.cp("status")["membership"]["head"] == decision["head"], "minority renewed")
    first.cp("restart")
    check(retry() == failed and first.cp("status")["automatic_renewal"]["state"] == "retry_scheduled",
          "restart lost retry deadline")
    output("minority persisted across restart", failures=failed["failures"],
           backoff_seconds=failed["retry_at_unix"] - failed["last_attempt_unix"])
    second.start()
    wait_for("majority reconnected", lambda: first.cp("confirm", second.name))
    def renewed():
        plan = engine("plan")
        return plan if plan["version"] > before["version"] else None
    after = wait_for("service majority renewal", renewed, 205)
    check(after["version"] == before["version"] + 1 and after["previous"] == digest and
          after["expires_unix"] - after["issued_unix"] == 7 * 86400, "invalid automatic extension")
    for key in before.keys() - {"previous", "version", "issued_unix", "expires_unix"}:
        check(before[key] == after[key], "renewal changed " + key)
    third.start()
    def converged():
        statuses = [n.cp("status") for n in nodes]
        return all(s["membership"]["head"] == statuses[0]["membership"]["head"] and
                   s["membership"]["head"]["version"] == after["version"] and
                   s["automatic_renewal"]["state"] == "waiting_for_renewal_window" and
                   not s["membership"]["pending"] for s in statuses)
    wait_for("offline manager caught up with receipts", converged, 65)
    def audits():
        return [event for n in nodes for event in map(json.loads, (n.root / "events.jsonl").read_text().splitlines())
                if event["action"] in ("automatic_renewal_committed", "automatic_renewal_recovered")]
    wait_for("renewal commit event", audits)
    check(len(audits()) == 1, "multiple managers claimed this renewal")
    version = first.cp("status")["membership"]["head"]
    third.cp("allow-sample", second.name, "180")
    output("service renewal converged", version=version["version"], head=version["digest"][:16],
           managers=len(nodes), unchanged_credentials=True, event=audits()[0]["action"],
           request=second.sample(third))


def check_delivery(manager, peer, result, expected):
    notice = [{"device": peer.name, "incarnation": 1, "state": expected}]
    check(result.get("retirement_delivery") == notice and result["decided"] == result["head"] and
          peer.name not in result["saved"] + result["pending"] and not result["revocation_proven"],
          f"unexpected retirement evidence: {result.get('retirement_delivery')}")
    event = json.loads((manager.root / "events.jsonl").read_text().splitlines()[-1])
    check(event["action"] == "retire" and event["result"]["retirement_delivery"] == notice and
          event["result"]["decided"] == result["head"], "retirement notice missing from audit")
    return result


def reconcile_delivery(manager, member, result, root):
    """Late acknowledgements are local files, never a reason to reconnect a retired peer."""
    receipt = root / ("receipt-" + member.name)
    notice = result["retirement_delivery"][0]["state"]
    prior = wait_for("local retirement observation", lambda: manager.cp("retirement", member.name, "1"))
    check((prior["signed_receipt"] is not None) == (notice == "acknowledged"),
          "local signed receipt does not match the observed delivery")
    manager.cp("retirement-receipt", receipt, fail=True)
    member.cp("retirement-receipt", receipt)
    member.cp("retirement-receipt", receipt, fail=True)
    raw = json.loads(receipt.read_text())
    check(raw["stored"] == result["decided"] and raw["who"] == member.name, "wrong proof")
    corrupt = root / ("corrupt-" + member.name)
    corrupt.write_text(json.dumps(dict(raw, signature="invalid")))
    for target, generation, proof in ((member.name, "2", receipt), (manager.name, "1", receipt),
                                      (member.name, "1", corrupt)):
        manager.cp("confirm-retirement", target, generation, proof, fail=True)
    confirm = ["confirm-retirement", member.name, "1", receipt]
    accepted = manager.cp(*confirm)
    check(accepted["state"] == "acknowledged" and accepted["decided"] == result["decided"] and
          not accepted["revocation_proven"] and accepted == manager.cp(*confirm), "proof not idempotent")
    retained = manager.cp("retirement", member.name, "1")
    check(retained["signed_receipt"]["decided"] == result["decided"] and
          not retained["revocation_proven"], "proof incorrectly recorded")
    check(member.cp("status")["state"] == "retired" and
          manager.cp("status")["membership"]["head"] == result["head"], "receipt changed membership")


def delayed_retirement(lab):
    """Simulate WAN delay on disposable namespace uplinks only."""
    manager = lab.first
    acknowledgements = 0
    for index in range(lab.args.repeats):
        member = lab.node()
        member.join(lab.netpin, manager, lab.root)
        manager.cp("allow-sample", member.name, "180")
        with ExitStack() as delays:
            for node in (member, manager):
                check(node.prefix == ["ip", "netns", "exec", node.name] and
                      not ip("-n", node.name, "route", "show", "default"), "expected an isolated node")
                command([*node.prefix, "tc", "qdisc", "add", "dev", "dev0", "root", "netem",
                         "delay", f"{lab.args.uplink_delay_ms}ms"])
                delays.callback(command, [*node.prefix, "tc", "qdisc", "del", "dev", "dev0", "root"])
            request = member.sample(manager)
            manager.cp("allow-sample", member.name, "0")
            member.cp("sample", manager.name, fail=True)
            start = time.monotonic()
            result = manager.cp("retire", member.name)
            output("delayed retirement proposed", round=index+1, version=result["head"]["version"],
                   notice=result.get("retirement_delivery"), request=request,
                   elapsed_ms=round((time.monotonic() - start) * 1000))
            wait_for("delayed retirement delivered", lambda: member.cp("status")["state"] == "retired", 10)
            check(member.cp("status")["membership"]["head"] == result["head"], "different final head")
            notice = result["retirement_delivery"][0]["state"]
            check(notice in ("acknowledged", "unconfirmed"), "missing retirement delivery state")
            check_delivery(manager, member, result, notice)
            acknowledgements += notice == "acknowledged"
        member.cp("start", fail=True)
        member.cp("sample", manager.name, fail=True)
        member.cp("stop")
        reconcile_delivery(manager, member, result, lab.root)
        output("delayed retirement saved", round=index+1, version=result["head"]["version"])
    output("delayed retirement delivery", uplink_delay_ms=lab.args.uplink_delay_ms,
           saved=lab.args.repeats, acknowledged=acknowledgements,
           unconfirmed=lab.args.repeats - acknowledgements, signed_after_reconciliation=lab.args.repeats)
    if lab.args.require_ack:
        check(acknowledgements == lab.args.repeats, "one or more in-band receipts were missing")


def held_sessions(lab):
    probe = lab.args.session_probe.resolve(strict=True)
    target, source, other = lab.first, lab.node(), lab.node()
    for n in (source, other):
        n.join(lab.netpin, target, lab.root)
    wait_for("source after third join", lambda: source.cp("verify", target.name))
    target.cp("allow-sample", source.name, "180")
    source.sample(target)
    # Positive control through the same authenticated client and registered endpoint.
    before = held_read(probe, source, target, lambda: None, "sample")
    denied = held_read(probe, source, target,
                       lambda: target.cp("allow-sample", source.name, "0"), "denied")
    check(denied == before, "grant withdrawal changed the last accepted sample")
    check("not authorized" in source.cp("sample", target.name, fail=True), "withdrawn grant usable")
    target.cp("restart")
    wait_for("target after restart", lambda: source.cp("verify", target.name))
    check("not authorized" in source.cp("sample", target.name, fail=True), "grant revived on restart")
    target.cp("allow-sample", source.name, "180")
    before = source.sample(target)
    other.cp("allow-sample", target.name, "180")
    control = target.sample(other)
    closed = held_read(probe, source, target,
                       lambda: check_delivery(target, source, target.cp("retire", source.name), "acknowledged"),
                       "closed")
    check(closed == before, "retired session changed the last accepted sample")
    wait_for("retired source", lambda: source.cp("status")["state"] == "retired")
    source.cp("sample", target.name, fail=True)
    source.cp("start", fail=True)
    wait_for("remaining member", lambda: target.cp("verify", other.name))
    retained = target.sample(other)
    target.cp("restart")
    wait_for("restarted target", lambda: other.cp("verify", target.name))
    source.cp("sample", target.name, fail=True)
    resumed = target.sample(other)
    check(len({control, retained, resumed}) == 3, "missing fresh independent reads")
    check(json.loads((target.root / "device/network/last-sample-received.json").read_text())["request_id"]
          == before, "old reader obtained a new receipt")
    output("withdrawal and retirement confirmed at service", mode=lab.mode, requests=[control, retained, resumed],
           network_revocation_proven=False)


def native_shutdown(lab):
    """Verify live revocation, unrelated access and native TUN shutdown/restart."""
    check(lab.mode == "tun", "native shutdown requires an isolated Linux TUN test")
    first, second, third = lab.first, lab.node(), lab.node()
    second.join(lab.netpin, first, lab.root)
    third.join(lab.netpin, first, lab.root)
    first.cp("allow-sample", second.name, "600")
    revoked_from_second = second.sample(first)
    second.cp("allow-sample", first.name, "600")
    first_to_second = first.sample(second)
    revoked_baseline = (revoked_from_second, first_to_second)

    first.cp("allow-sample", third.name, "600")
    retained_from_third = third.sample(first)
    third.cp("allow-sample", first.name, "600")
    retained_from_first = first.sample(third)
    retained_baseline = (retained_from_third, retained_from_first)

    for node, expected in ((first, {second.ip, third.ip}),
                           (second, {first.ip, third.ip}),
                           (third, {first.ip, second.ip})):
        _, _, peers = node.native_filter()
        check(peers == expected,
              f"kernel allow set mismatch on {node.name}: expected={sorted(expected)} actual={sorted(peers)}")

    changed = check_delivery(first, second, first.cp("retire", second.name), "acknowledged")
    wait_for("retired decision on retained peer", lambda:
             third.cp("status")["membership"]["head"]["digest"] == changed["head"]["digest"])
    wait_for("revoked node observed decision", lambda:
             second.cp("status")["membership"]["head"]["digest"] == changed["head"]["digest"])
    wait_for("retired TUN filter removal", second.native_filter_stopped)
    check(second.cp("status")["state"] == "retired",
          "revoked identity did not report retirement")
    second.cp("start", fail=True)
    wait_for("retired identity remains stopped", second.native_filter_stopped)
    old_attempt = second.cp("sample-status")["last_attempt"]["request_id"]
    retired_error = second.cp("sample", first.name, fail=True)
    check(bool(retired_error) and
          second.cp("sample-status")["last_attempt"]["request_id"] == old_attempt,
          "retired identity created a new sample attempt")
    wait_for("revoked source removed from live filter", lambda:
             first.native_filter()[2] == {third.ip})
    wait_for("retained peer filter updated", lambda:
             third.native_filter()[2] == {first.ip})

    previous_receipt = json.loads((first.root / "device/network/last-sample-received.json").read_text())
    second.cp("sample", first.name, fail=True)
    current_receipt = json.loads((first.root / "device/network/last-sample-received.json").read_text())
    check(current_receipt == previous_receipt,
          "retired peer produced a fresh sample after its source address was removed")
    retained = (third.sample(first), first.sample(third))
    check(all(new != old for new, old in zip(retained, retained_baseline)),
          "unrelated peer did not complete a fresh sample after revocation")
    check(second.cp("sample-status")["last_success"]["request_id"] == revoked_baseline[0],
          "retired peer replaced its last confirmed request")
    filter_sources = {first.name: sorted(first.native_filter()[2]),
                      third.name: sorted(third.native_filter()[2])}
    output("native source revoked", version=changed["head"]["version"],
           retired_start_rejected=True, retired_sample_rejected=True,
           retained_filter_sources=filter_sources, unrelated_requests=retained)

    third.cp("stop")
    third.assert_native_filter_stopped()
    _, _, first_filter = first.native_filter()
    check(first_filter == {third.ip}, "stopping one member altered another live filter")

    third.start()
    wait_for("peer after native restart", lambda: third.cp("verify", first.name))
    wait_for("restored native lease", lambda: third.native_filter()[2] == {first.ip})
    resumed = third.sample(first), first.sample(third)
    check(all(new != old for new, old in zip(resumed, retained)),
          "native restart reused a stale sample")

    def paused():
        started = time.monotonic()
        wait_for("lease expired while supervisor paused", lambda: not third.native_filter()[2], 20)
        elapsed_ms = round((time.monotonic() - started) * 1000)
        check(third.native_interface_present(), "paused service lost TUN before lease expiry")
        check(third.cp("status")["state"] == "unconfirmed", "stale health reported ready")
        before = (third.root / "device/network/last-sample-received.json").read_bytes()
        first.cp("sample", third.name, fail=True)
        check((third.root / "device/network/last-sample-received.json").read_bytes() == before,
              "new sample delivered after lease expiry")
        output("paused supervisor lease expired", elapsed_ms=elapsed_ms, sample_blocked=True)

    third.crash_supervisor(during_pause=paused)
    wait_for("resumed supervisor restored only current leases", lambda: third.native_filter()[2] == {first.ip})
    wait_for("supervisor health refreshed", lambda: third.cp("status")["state"] == "ready_local")
    fresh = first.sample(third)
    check(fresh not in retained + resumed, "lease renewal returned an old receipt")
    output("lease resumed", request=fresh)
    third.crash_supervisor()
    wait_for("crashed supervisor lock release", lambda: not third.cp("status")["running"])
    wait_for("child TUN removal after supervisor crash", lambda: not third.native_interface_present())
    table, interface, _ = third.native_filter()
    # Hold a persistent TUN with the old name after the real child exited.
    # This is local to the node's network namespace and has no addresses.
    command([*third.prefix, "ip", "tuntap", "add", "dev", interface, "mode", "tun"])
    try:
        error = third.cp("stop", fail=True)
        check("native overlay filter cleanup is unconfirmed" in error,
              "cleanup was confirmed with the residual TUN present")
        check(third.native_filter()[2] == set(), "residual TUN retained a source lease")
        check("counter" in command([*third.prefix, "nft", "list", "chain", "inet", table, "input"]).decode(),
              "missing residual ingress filter")
        third.cp("uninstall", "keep-state", fail=True)
        third.cp("start", fail=True)
        check(not third.cp("status")["running"] and third.native_filter()[2] == set(),
              "unconfirmed shutdown reopened the protected interface")
    finally:
        command([*third.prefix, "ip", "tuntap", "del", "dev", interface, "mode", "tun"])
    cleanup_error = third.cp("stop", fail=True)
    check("exited without confirming shutdown" in cleanup_error and
          "native overlay filter cleanup is unconfirmed" not in cleanup_error,
          "unclean supervisor exit or kernel cleanup was misreported")
    third.assert_native_filter_stopped()
    third.start()
    wait_for("peer after crash recovery", lambda: third.cp("verify", first.name))
    recovered = third.sample(first), first.sample(third)
    check(all(new != old for new, old in zip(recovered, resumed)),
          "crash recovery reused a stale sample")
    # Emulate automatic service restart without an intervening stop command.
    third.crash_supervisor()
    wait_for("second TUN removal", lambda: not third.native_interface_present())
    third.native_filter()
    third.start()
    wait_for("peer after direct restart", lambda: third.cp("verify", first.name))
    check(third.native_filter()[2] == {first.ip}, "restored a revoked address after crash")
    direct = third.sample(first), first.sample(third)
    check(len(set(retained + resumed + recovered + direct)) == 8,
          "restarted node reused a prior request")
    output("native supervisor crash recovered", both_children_exited=True,
           residual_tun_blocked=True, residual_filter_removed=True,
           requests=recovered, immediate_restart=direct)

    for node in (third, first):
        node.cp("stop")
        node.assert_native_filter_stopped()
    # An unrelated table with the same name must survive both cleanup and
    # startup attempts. This table exists solely in our test namespace.
    table, _ = third.native_filter_names()
    nft = [*third.prefix, "nft"]
    command([*nft, "create", "table", "inet", table])
    try:
        command([*nft, "add", "chain", "inet", table, "unrelated"])
        baseline = command([*nft, "list", "table", "inet", table])
        third.cp("stop", fail=True)
        third.cp("start", fail=True)
        third.cp("uninstall", "keep-state", fail=True)
        check(command([*nft, "list", "table", "inet", table]) == baseline and
              not third.native_interface_present(), "unrelated table changed or TUN reopened")
    finally:
        command([*nft, "delete", "table", "inet", table])
    third.start()
    third.cp("stop")
    third.assert_native_filter_stopped()
    output("foreign table preserved", name_collision_blocked=True)
    output("native filter resumed and stopped", first_request=retained,
           resumed_request=resumed, revoked_request=revoked_baseline,
           nodes=3, mode="tun")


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
    if lab.args.member_changes:
        result = b.cp("members-since", str(before["version"]), before["digest"])
        current = b.cp("members")
        check(result["missed"] and result["snapshot"] == current and
              not current["members"][b.name]["manager"], "missed manager rotation")
        check(not b.cp("members-since", str(current["version"]), current["digest"])["changes"],
              "unchanged version produced a new event")
        b.cp("members-since", str(current["version"]), before["digest"], fail=True)
        observation = b.cp("path", a.name)
        check(observation["state"] in ("direct", "relay", "unknown")
              and not observation["service_verified"]
              and observation["valid_until_unix"] <= current["expires"], "invalid path proof")
        output("signed member changes and path", version=current["version"], path=observation["state"])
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
        self.realigned = []
        self.parallel_setup = []
        self.worker = threading.Thread(target=self.read, daemon=True)

    def read(self):
        while not self.done.is_set():
            start = time.monotonic()
            wall_started = time.time_ns()
            try:
                request = self.source.sample(self.target)
                if time.monotonic() - start > .55:
                    received = (self.target.root / "device/network/last-sample-received.json").stat().st_mtime_ns
                    sent = (self.source.root / "device/network/last-sample-sent.json").stat().st_mtime_ns
                    output("slow independent request", request=request,
                           latency_ms=round(1000*(time.monotonic()-start)),
                           until_received_ms=round((received-wall_started)/1e6), reply_ms=round((sent-received)/1e6),
                           head=json.loads((self.source.root / "device/network/last-sample-sent.json").read_text())["head"]["version"])
                attempt = json.loads((self.source.root / "device/network/last-sample-attempt.json").read_text())
                check(attempt["request_id"] == request and attempt["outcome"] == "confirmed",
                      "independent operation has no matching attempt")
                if attempt.get("realigned"):
                    self.realigned.append(request)
                if attempt.get("parallel_setup"):
                    self.parallel_setup.append(request)
                result = (request, "")
            except Exception as e:
                def state(n):
                    try:
                        status = json.loads((n.root / "service.json").read_text())
                        return {k: status.get(k) for k in ("state", "version", "checked_unix")}
                    except (OSError, ValueError, AttributeError):
                        return {"state": "unavailable"}
                output("independent request failed", source=state(self.source), target=state(self.target),
                       reason=str(e)[:140])
                result = ("", str(e)[:150])
            self.outcomes.append((start, time.monotonic(), *result))
            self.done.wait(.15)

    def __enter__(self):
        self.worker.start()
        try:
            wait_for("control baseline", lambda: len(self.outcomes) >= 4)
        except BaseException:
            self.done.set()
            self.worker.join(timeout=30)
            raise
        return self

    def __exit__(self, exc_type, value, trace):
        active = self.worker.is_alive()
        self.done.set()
        self.worker.join(timeout=30)
        check(not self.worker.is_alive(), "worker still running")
        check(active, "independent reader stopped before the end of the changes")
        good = [(start, end, request) for start, end, request, e in self.outcomes if not e]
        errors = [error for _, _, _, error in self.outcomes if error]
        check(len(good) >= 2, "too few good samples")
        p95 = sorted(1000 * (b-a) for a, b, _ in good)[math.ceil(.95 * len(good))-1]
        gap = max(1000*(two[1]-one[1]) for one, two in zip(good, good[1:]))
        output("independent requests", total=len(self.outcomes), failed=len(errors), reason=errors[:2],
               p95_ms=round(p95, 2), max_gap_ms=round(gap, 2), request=good[-1][2],
               realigned=self.realigned, parallel_setup=self.parallel_setup,
               duplicate_ids=len(good) - len(set(row[2] for row in good)))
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


def churn(lab):
    """Retain a verified direct path between two ordinary, independent members."""
    manager, source, target = lab.first, lab.node(), lab.node()
    for index, node in enumerate((source, target), 2):
        node.join(lab.netpin, manager, lab.root)
        node.cp("stop")
        address = ("127.0.0.1:" + str(free_port()) if lab.mode == "loopback"
                   else f"192.168.86.{index}:21100")
        node.cp("listener", address)
        node.start()
        wait_for("member after enabling listener", lambda: node.cp("confirm", manager.name))
    if lab.mode == "loopback":
        # Loopback addresses are not consistently discovered as direct
        # candidates. Make the target's local listener a signed contact.
        contacts = json.loads((manager.root / "device/genesis.json").read_text())["contacts"]
        contacts.append(dict(id=target.name, domain=target.site, relay_only=False, endpoint=address))
        contact_file = lab.root / "extra-contact.json"
        contact_file.write_text(json.dumps(contacts))
        change = manager.cp("contacts", contact_file)
        wait_for("target contact installed", lambda: all(
            n.cp("status")["membership"]["head"] == change["head"] for n in (source, target)))
    target.cp("allow-sample", source.name, "600")
    wait_for("unrelated members direct", lambda: source.cp("verify", target.name)["via"] == "direct", 60)
    original = source.sample(target)
    output("stable direct pair", request=original, mode=lab.mode)
    with Control(source, target):
        other = lab.node()
        other.join(lab.netpin, manager, lab.root)
        manager.cp("allow-sample", other.name, "600")
        other.sample(manager)
        move_peer(lab, manager, other)
        other.cp("stop")
        other.cp("uninstall", "keep-state")
        other.install(lab.args.first, lab.args.pin)
        other.start()
        wait_for("reinstalled identity", lambda: other.cp("verify", manager.name))
        request = other.sample(manager)
        other.cp("stop")
        removed = manager.cp("retire", other.name)
        check_delivery(manager, other, removed, "unconfirmed")
        history = manager.cp("export", lab.root / "retired-history")
        other.cp("import", history["history"], history["head"])
        reconcile_delivery(manager, other, removed, lab.root)
        substitute = Node(lab.root, other.name + "-replacement", other.prefix, 6, lab.mode,
                          lab.args.first, lab.args.pin)
        lab.stack.callback(substitute.cleanup)
        substitute.name = other.name
        substitute.opts.append("generation=2")
        proof = substitute.join(lab.netpin, manager, lab.root)
        check(proof["incarnation"] == 2, "replacement did not acquire a new generation")
        check("not authorized" in substitute.cp("sample", manager.name, fail=True), "old grant inherited")
        manager.cp("allow-sample", other.name, "120")
        new = substitute.sample(manager)
        other.cp("start", fail=True)
        prior = manager.cp("retirement", other.name, "1")
        check(prior["signed_receipt"]["decided"] == removed["decided"] and
              new != request, "lost evidence after replacement")
        wait_for("all remaining members acknowledged", lambda: not manager.cp("status")["membership"]["pending"])
        output("reinstalled and replaced under load", old=request, new=new, version=proof["head"]["version"])
        if lab.mode != "tun":
            for node in (source, target):
                events = [e["result"] for e in map(json.loads, (node.root/"events.jsonl").read_text().splitlines())
                          if e["action"] == "refresh_forwards" and e["result"]["version"] > proof["head"]["version"] - 4]
                output("local forwarding changes", node=node.name, changes=events)
                check(len(events) == 4 and all(e["confirmed"] for e in events),
                      "missing verified live update to the forwarding set")
    check(source.cp("verify", target.name)["via"] == "direct", "independent path changed")
    check(source.sample(target) != original, "missing independent final receipt")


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
        if "retirement_delivery" in result:
            check_delivery(replacement, a, result, "unconfirmed")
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
    p.add_argument("--member-changes", action="store_true", help="check the source package member cursor API")
    p.add_argument("first", type=Path)
    p.add_argument("upgrade", type=Path, nargs="?", help="second archive, omitted for --smoke")
    p.add_argument("pin")
    p.add_argument("--mode", choices=("loopback", "userspace", "tun"), default="loopback")
    scenarios = p.add_mutually_exclusive_group()
    scenarios.add_argument("--smoke", action="store_true", help="one archive, two temporary nodes")
    scenarios.add_argument("--shutdown", action="store_true",
                           help="verify Linux TUN filter withdrawal and service restart")
    scenarios.add_argument("--session-probe", type=Path,
                           help="trusted Rust lib test executable for held sessions")
    scenarios.add_argument("--delayed-retirement", action="store_true",
                           help="Linux userspace retirement over delayed isolated uplinks")
    p.add_argument("--uplink-delay-ms", type=int, help="1..200 ms per simulated uplink, default 80")
    p.add_argument("--require-ack", action="store_true", help="require every in-band retirement receipt")
    scenarios.add_argument("--renewal", action="store_true",
                           help="three installed managers using real service timers and short initial expiry")
    scenarios.add_argument("--expiry", action="store_true",
                           help="let a signed decision expire with only a minority online")
    scenarios.add_argument("--churn", action="store_true",
                           help="enroll, move, reinstall and replace during independent reads")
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
        keys = ("first",)
        run = smoke
    elif args.churn:
        if args.upgrade or args.systemd or args.repeats != 1:
            p.error("--churn takes one archive and one repetition without --systemd")
        keys, run = ("first",), churn
    elif args.renewal:
        if args.upgrade or args.systemd or args.repeats != 1:
            p.error("--renewal takes one archive and one repetition without --systemd")
        keys, run = ("first",), scheduled_renewal
    elif args.expiry:
        if args.upgrade or args.systemd or args.repeats != 1:
            p.error("--expiry takes one archive and one repetition without --systemd")
        keys, run = ("first",), publication_expiry
    elif args.delayed_retirement:
        if args.upgrade or args.mode != "userspace" or args.systemd:
            p.error("--delayed-retirement takes one archive and --mode userspace")
        keys, run = ("first",), delayed_retirement
    elif args.session_probe:
        if args.upgrade or args.systemd or args.repeats != 1:
            p.error("--session-probe takes one archive and one repetition without --systemd")
        keys, run = ("first",), held_sessions
    elif args.shutdown:
        if args.upgrade or args.mode != "tun" or args.systemd or args.repeats != 1:
            p.error("--shutdown requires one archive, --mode tun and one repetition without --systemd")
        keys, run = ("first",), native_shutdown
    else:
        if not args.upgrade:
            p.error("provide two archives, or use --smoke with a single archive")
        keys = ("first", "upgrade")
        run = discovery if args.discovery else routes if args.routes else failover if args.failover else lifecycle
    if (args.uplink_delay_ms is not None or args.require_ack) and not args.delayed_retirement:
        p.error("uplink delay and in-band assertions require --delayed-retirement")
    if args.uplink_delay_ms is None:
        args.uplink_delay_ms = 80
    if not 1 <= args.uplink_delay_ms <= 200:
        p.error("choose 1..200 ms of isolated uplink delay")
    if args.member_changes and run is not lifecycle:
        p.error("--member-changes is a two-version lifecycle check")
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
