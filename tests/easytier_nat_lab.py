"""EasyTier UDP hole punching behind two isolated Linux NAT gateways.

Run inside a disposable Linux VM. The test addresses never leave its network
namespaces. There is no static port forward, UPnP, external STUN, or host rule.
"""
import argparse
import os
from contextlib import ExitStack
from pathlib import Path
import selectors
import socket
import struct
import sys
import tempfile

from easytier_linux_lab import NamespaceLab, check, command, quiet, wait_for

PREFIX = "198.51.100"
STUN_IPS = (PREFIX + ".2", PREFIX + ".20")
STUN_PORTS = (3478, 3479)
COOKIE = 0x2112A442


def serve_stun(ready):
    """Small RFC 5389 IPv4 Binding fixture, including RFC 5780 CHANGE-REQUEST."""
    with ExitStack() as stack:
        poll = stack.enter_context(selectors.DefaultSelector())
        sockets = {}
        for ip in STUN_IPS:
            for port in STUN_PORTS:
                sock = stack.enter_context(socket.socket(socket.AF_INET, socket.SOCK_DGRAM))
                sock.bind((ip, port))
                poll.register(sock, selectors.EVENT_READ, (ip, port))
                sockets[(ip, port)] = sock
        Path(ready).touch()
        def address(kind, ip, port):
            bits = int.from_bytes(socket.inet_aton(ip), "big")
            if kind == 0x0020:
                bits ^= COOKIE
                port ^= COOKIE >> 16
            return struct.pack("!HHBBHI", kind, 8, 0, 1, port, bits)
        while True:
            for key, _ in poll.select():
                data, source = key.fileobj.recvfrom(2048)
                if len(data) < 20:
                    continue
                kind, length, cookie, tid = struct.unpack_from("!HHI12s", data)
                if kind != 1 or cookie != COOKIE or len(data) != length + 20:
                    continue
                flags = 0
                i = 20
                while i + 4 <= len(data):
                    attr, size = struct.unpack_from("!HH", data, i)
                    i += 4
                    if i + size > len(data):
                        break
                    if attr == 3 and size == 4:
                        flags, = struct.unpack_from("!I", data, i)
                    i += (size + 3) & ~3
                ip, port = key.data
                other = (STUN_IPS[1 - STUN_IPS.index(ip)], STUN_PORTS[1 - STUN_PORTS.index(port)])
                out = (other[0] if flags & 4 else ip, other[1] if flags & 2 else port)
                body = address(0x0020, *source) + address(0x802C, *other)
                sockets[out].sendto(struct.pack("!HHI12s", 0x0101, len(body), COOKIE, tid) + body, source)


class NatLab(NamespaceLab):
    def __init__(self, stack, directory, mode):
        super().__init__(stack, directory, prefix=PREFIX)
        self.external = dict(self.underlay)
        self.gate = {}
        for i, n in enumerate(("C", "Mac"), start=1):
            self.put_behind_nat(n, i, mode)
        self.scope["stun"] = self.ns["D"]
        command("ip", "-n", self.ns["D"], "addr", "add", STUN_IPS[1] + "/24", "dev", "underlay")
        flag = directory / "stun-ready"
        self.spawn("stun", [sys.executable, "-B", str(Path(__file__).resolve()), "--stun-fixture", str(flag)])
        wait_for("private STUN fixture", flag.is_file, 5)

    def put_behind_nat(self, n, i, mode):
        client = self.ns[n]
        gate = client + "-gw"
        self.gate[n] = gate
        command("ip", "netns", "add", gate)
        self.stack.callback(quiet, "ip", "netns", "del", gate)
        command("ip", "-n", gate, "link", "set", "lo", "up")
        command("ip", "-n", client, "link", "set", "underlay", "netns", gate)
        command("ip", "-n", gate, "link", "set", "underlay", "name", "wan")
        command("ip", "-n", gate, "addr", "replace", self.external[n] + "/24", "dev", "wan")
        command("ip", "-n", gate, "link", "set", "wan", "up")
        command("ip", "-n", gate, "link", "add", "lan", "type", "veth", "peer", "name", "underlay", "netns", client)
        subnet = f"172.29.{70 + i}"
        command("ip", "-n", gate, "addr", "add", subnet + ".1/24", "dev", "lan")
        command("ip", "-n", gate, "link", "set", "lan", "up")
        self.underlay[n] = subnet + ".2"
        self.url[n] = f"tcp://{self.underlay[n]}:11010"
        command("ip", "-n", client, "addr", "add", self.underlay[n] + "/24", "dev", "underlay")
        command("ip", "-n", client, "link", "set", "underlay", "up")
        command("ip", "-n", client, "route", "add", PREFIX + ".0/24", "via", subnet + ".1")
        command("ip", "netns", "exec", gate, "sysctl", "-qw", "net.ipv4.ip_forward=1")
        dynamic = ""
        admit = ""
        track = ""
        if mode == "address-filter":
            # UDP may come back from any port on an address already contacted
            # by that socket. The gateway has exactly one client and preserves
            # the UDP source port when it creates a public mapping.
            dynamic = f"""
          set seen_udp {{ type ipv4_addr . inet_service; flags dynamic, timeout; timeout 90s; }}
          chain prerouting {{
            type nat hook prerouting priority dstnat; policy accept;
            iifname "wan" ip daddr {self.external[n]} ip saddr . udp dport @seen_udp dnat to {self.underlay[n]}
          }}
            """
            admit = 'iifname "wan" oifname "lan" ct status dnat accept'
            track = 'iifname "lan" oifname "wan" meta l4proto udp update @seen_udp { ip daddr . udp sport }'
        unanswered = ""
        if mode == "port-filter-drop":
            # Plain Linux gateways answer unsolicited UDP on a closed port.
            # This variant silently drops those packets before local delivery.
            unanswered = """
          chain input {
            type filter hook input priority filter; policy accept;
            iifname "wan" meta l4proto udp drop
          }
            """
        self.filter(gate, f"""table ip cp_nat {{
          {dynamic}
          {unanswered}
          chain forward {{
            type filter hook forward priority filter; policy drop;
            {track}
            iifname "lan" oifname "wan" ip daddr {PREFIX}.0/24 accept
            iifname "wan" oifname "lan" ct state {{ established, related }} accept
            {admit}
          }}
          chain postrouting {{
            type nat hook postrouting priority srcnat; policy accept;
            oifname "wan" ip saddr {subnet}.0/24 snat to {self.external[n]}
          }}
        }}""")

    def filter(self, gate, policy):
        command("ip", "netns", "exec", gate, "nft", "-f", "-", input=policy.encode())

    def report_network(self):
        for name, peer in (("Mac", "C"), ("C", "Mac")):
            info = self.ask(name, "node")["stun_info"]
            check(self.external[name] in info.get("public_ip", []), name + " STUN did not see NAT address")
            row = next(item for item in self.ask(name, "peer") if item["ipv4"] == self.ip[peer])
            print(name, "STUN UDP type", info["udp_nat_type"], "mapped", info["public_ip"],
                  "path", row["cost"], "tunnel", row.get("tunnel_proto", row.get("tunnel", "")), flush=True)

    def block_direct(self):
        peer = self.external["Mac"]
        self.filter(self.gate["C"], f"""table ip cp_link {{
          chain forward {{
            type filter hook forward priority -5; policy accept;
            iifname "wan" ip saddr {peer} drop
            oifname "wan" ip daddr {peer} drop
          }}
        }}""")

    def restore_direct(self):
        command("ip", "netns", "exec", self.gate["C"], "nft", "delete", "table", "ip", "cp_link")


def main():
    check(os.uname().sysname == "Linux" and os.geteuid() == 0, "requires root in a disposable Linux VM")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=("address-filter", "port-filter", "port-filter-drop"),
                        default="address-filter")
    args = parser.parse_args()
    with ExitStack() as stack:
        folder = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        lab = NatLab(stack, folder, args.mode)
        lab.block_direct()
        lab.start("B")
        stun = tuple(f"{addr}:{STUN_PORTS[0]}" for addr in STUN_IPS)
        lab.start("C", ["B"], stun=stun)
        lab.start("Mac", ["B"], stun=stun)
        lab.launch_apps()
        lab.verify("two distinct NATs, only initial relay available", "B", 40)
        lab.restore_direct()
        try:
            lab.verify("UDP hole punching through " + args.mode + " NATs", "DIRECT", 100)
        except TimeoutError:
            lab.report_network()
            lab.verify("the relay continues to carry new requests without direct", "B", 10)
            raise
        lab.report_network()
        lab.block_direct()
        lab.verify("block only inter-NAT route, retain relay", "B", 55)
        lab.restore_direct()
        lab.verify("UDP direct restored", "DIRECT", 100)
        lab.report_network()


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--stun-fixture":
        serve_stun(sys.argv[2])
    else:
        main()
