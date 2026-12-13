"""Exercise the two bootstrap policies on loopback inside a private Linux network.

Invoke with unshare --net or systemd PrivateNetwork=yes. Supply the two
templates from scripts/test_member_reply.py on stdin. No project host is used.
"""
from contextlib import closing
import json
import os
import socket
import subprocess
import sys


def check(ok):
    if not ok:
        raise RuntimeError("unexpected result in private member network")


def run(old, new):
    # Never change anything in the host's network namespace.
    check(os.readlink("/proc/self/ns/net") != os.readlink("/proc/1/ns/net"))
    check(set(name for _, name in socket.if_nameindex()) == {"lo"})
    check(not subprocess.check_output(["nft", "list", "tables"]).strip())
    before, after = [raw.replace("cp-et0", "lo").replace("10.222.7.", "127.0.0.") for raw in (old, new)]
    # Use two loopback addresses in this namespace. The selector under
    # test is the same input chain as in the installed Linux member.
    with closing(socket.socket()) as server:
        server.bind(("127.0.0.4", 0))
        server.listen(3)
        server.settimeout(2)
        for data, expected in ((before, False), (after, True), (before, False)):
            data = data.replace("  type filter hook input priority -5; policy accept;",
                                '  type filter hook input priority -5; policy accept;\n'
                                '  iifname "lo" ip daddr 127.0.0.4 accept')
            for params in (["-c"], []):
                subprocess.run(["nft", *params, "-f", "-"], input=data.encode(), check=True, timeout=5)
            with closing(socket.socket()) as client:
                client.bind(("127.0.0.3", 0))
                client.settimeout(.6)
                try:
                    client.connect(server.getsockname())
                except TimeoutError:
                    check(not expected)
                    print("previous policy: no reply", flush=True)
                    continue
                check(expected)
                with closing(server.accept()[0]) as peer:
                    peer.sendall(b"received")
                    check(client.recv(8) == b"received")
                print("established reply: received", flush=True)


if __name__ == "__main__":
    run(*json.load(sys.stdin))
