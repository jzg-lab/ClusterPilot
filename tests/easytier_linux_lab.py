"""TUN and independent underlay addresses in disposable Linux namespaces.

Run only in a dedicated Linux test VM, using sudo. No host IP, default
routes, internet access, persistent config or existing namespaces are used.
"""
import json
import os
from pathlib import Path
import secrets
import subprocess
import tempfile
import time
from contextlib import ExitStack

from easytier_lab import Lab, LOOP, check, stop, wait_for

MEMBERS = ("B", "D", "C", "Mac")


def command(*args, **kw):
    return subprocess.run(args, check=True, timeout=15, capture_output=True, **kw)


def quiet(*args):
    subprocess.run(args, timeout=5, capture_output=True, check=False)


class NamespaceLab(Lab):
    def __init__(self, stack, directory, prefix="192.168.86", *, members=MEMBERS,
                 origin="Mac", dest="C"):
        super().__init__(stack, directory, nodes=members, origin=origin, dest=dest)
        tag = secrets.token_hex(3)
        self.ns = {n: f"cp-{tag}-{n}" for n in members}
        self.underlay = {n: f"{prefix}.{i}" for i, n in enumerate(members, start=1)}
        self.url = {n: f"tcp://{self.underlay[n]}:11010" for n in members}
        self.rpc = dict.fromkeys(members, 15899)
        self.target = self.forward = 7411
        self.local = 7410
        self.scope = {**self.ns, "rust": self.ns[dest], "go": self.ns[origin]}
        bridge = "cpb" + tag
        command("ip", "link", "add", bridge, "type", "bridge")
        stack.callback(quiet, "ip", "link", "delete", bridge)
        command("ip", "link", "set", bridge, "up")
        for i, n in enumerate(members):
            ns = self.ns[n]
            edge = "cpe" + tag + str(i)
            command("ip", "netns", "add", ns)
            stack.callback(quiet, "ip", "netns", "del", ns)
            command("ip", "link", "add", edge, "type", "veth", "peer", "name", "underlay", "netns", ns)
            command("ip", "link", "set", edge, "master", bridge)
            command("ip", "link", "set", edge, "up")
            command("ip", "-n", ns, "link", "set", "lo", "up")
            command("ip", "-n", ns, "link", "set", "underlay", "up")
            command("ip", "-n", ns, "addr", "add", self.underlay[n] + "/24", "dev", "underlay")

    def spawn(self, key, args, **env):
        super().spawn(key, ["ip", "netns", "exec", self.scope[key], *args], **env)

    def ask(self, n, *args):
        check(self.procs[n].poll() is None, f"{n} exited")
        try:
            reply = command("ip", "netns", "exec", self.ns[n], self.cli,
                            "-p", f"{LOOP}:{self.rpc[n]}", "-o", "json", *args, env=self.env)
        except subprocess.CalledProcessError as e:
            raise ConnectionError(n + " RPC unavailable") from e
        return json.loads(reply.stdout)

    def start(self, n, peers=(), auto=True, stun=(), *, credential=None, member_file=None):
        cfg = self.directory / (n + ".toml")
        cfg.write_text('instance_id = "' + self.instances[n] + '"\n')
        args = [self.core, "-c", str(cfg), "--network-name", self.network, "--instance-name", "cp-lab-" + n,
                "--hostname", n, "--secure-mode", "true", "--private-mode", "true",
                "--disable-upnp", "--disable-tcp-hole-punching",
                "--disable-ipv6", "--stun-servers", *stun, "--stun-servers-v6", "--accept-dns", "false",
                "--rpc-portal", f"{LOOP}:{self.rpc[n]}", "--ipv4", self.ip[n] + "/24",
                "--listeners", self.url[n], "--dev-name", "cplab0"]
        if not stun:
            args.append("--disable-udp-hole-punching")
        elif os.environ.get("CP_LAB_LOG_DIR"):
            log_dir = Path(os.environ["CP_LAB_LOG_DIR"]) / n
            log_dir.mkdir(parents=True, exist_ok=True)
            args.extend(["--file-log-dir", str(log_dir), "--file-log-level", "debug", "--file-log-size", "2"])
        if auto and not stun:
            args.extend(["--mapped-listeners", self.url[n]])
        elif not auto:
            args.append("--disable-p2p")
        if peers:
            args.extend(["--peers", *(self.url[p] for p in peers)])
        if member_file is not None:
            args.extend(["--credential-file", str(member_file)])
        if credential:
            self.spawn(n, args, ET_CREDENTIAL=credential)
        else:
            self.spawn(n, args, ET_NETWORK_SECRET=self.secret, ET_LOCAL_PRIVATE_KEY=self.keys[n])
        wait_for(n + " startup", lambda: self.ask(n, "node"), 10)
        def tun():
            try:
                info = command("ip", "-n", self.ns[n], "-j", "addr", "show", "dev", "cplab0")
            except subprocess.CalledProcessError:
                return False
            return self.ip[n] in str(info.stdout)
        wait_for(n + " TUN ready", tun, 10)

    def launch_apps(self):
        # A Rust Linux binary is optional when just checking the network. With
        # the legacy Go target, the source still carries a unique test identity.
        super().launch_apps(target_ip=self.ip[self.dest], dial_ip=self.ip[self.dest],
                            legacy_target=not os.environ.get("CP_RUST_NODE"))

    def query(self):
        python = '''import json, sys, urllib.request, urllib.error
port, credential, dest = sys.argv[1:4]
with open(credential) as file:
    token = file.read().strip()
req = urllib.request.Request("http://127.0.0.1:"+port+"/v1/nodes/"+dest+"/hostname",
                             headers={"Authorization":"Bearer "+token})
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
try:
    reply = opener.open(req, timeout=10)
except urllib.error.HTTPError as e:
    reply = e
with reply:
    print(json.dumps(json.load(reply)))
'''
        try:
            p = command("ip", "netns", "exec", self.ns[self.origin], "python3", "-c", python,
                        str(self.local), self.token_file, self.dest)
        except subprocess.CalledProcessError as e:
            raise ConnectionError("local query caller unavailable") from e
        return json.loads(p.stdout)

    def block_direct(self):
        peer = self.underlay["Mac"]
        policy = f"""table inet cp_lab {{
            chain from_mac {{ type filter hook input priority 0; policy accept; ip saddr {peer} drop; }}
            chain to_mac {{ type filter hook output priority 0; policy accept; ip daddr {peer} drop; }}
        }}
"""
        command("ip", "netns", "exec", self.ns["C"], "nft", "-f", "-", input=policy.encode())

    def restore_direct(self):
        command("ip", "netns", "exec", self.ns["C"], "nft", "delete", "table", "inet", "cp_lab")


def main():
    check(os.uname().sysname == "Linux" and os.geteuid() == 0, "requires root in an isolated Linux VM")
    with ExitStack() as stack:
        d=Path(stack.enter_context(tempfile.TemporaryDirectory()))
        lab=NamespaceLab(stack,d)
        lab.start("B")
        lab.start("C", ["B"])
        lab.start("Mac", ["B"])
        lab.launch_apps()
        lab.verify("auto direct, distinct virtual hosts", "DIRECT", 45)
        lab.block_direct()
        lab.verify("block only Mac-C underlay path", "B", 50)
        lab.restore_direct()
        lab.verify("direct path restored", "DIRECT", 50)
        stop(lab.procs["B"])
        lab.verify("only contact removed while direct", "DIRECT")
        check(lab.procs["C"].poll() is None and lab.procs["rust"].poll() is None, "target stopped")


if __name__ == "__main__":
    main()
