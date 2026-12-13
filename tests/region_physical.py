"""Opt-in Mac physical route for the authorized two-host no-TUN trial only.

Each data socket is pinned to one enrolled relay's disposable listener. Administrative
SSH uses the same scoped interface and existing strictly checked host aliases.
"""
import ipaddress
import json
import os
from pathlib import Path
import re
import select
import shlex
import socket
import subprocess
import sys
import threading

from easytier_lab import check, LOOP


def interface(name):
    check(sys.platform == "darwin" and re.fullmatch(r"en[0-9]{1,3}", name), "physical Mac interface only")
    raw = subprocess.check_output(["/sbin/route", "-n", "get", "-ifscope", name, "default"],
                                  stderr=subprocess.DEVNULL, text=True, timeout=3)
    check(re.search(r"^\s*interface: " + name + r"\s*$", raw, re.M), "no physical default route")
    return socket.if_nametoindex(name)


def options(name, alias):
    check(re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]+", alias), "use approved alias")
    interface(name)
    command = shlex.join(["/usr/bin/python3", "-B", str(Path(__file__).resolve()), name, alias])
    return ["-oProxyCommand=" + command]


def dial(index, ip, port):
    addr = ipaddress.IPv4Address(ip)
    check(addr.is_global and not addr.is_multicast, "public endpoint required")
    sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    try:
        sock.setsockopt(socket.IPPROTO_IP, 25, index)  # Darwin IP_BOUND_IF
        sock.settimeout(9)
        sock.connect((ip, port))
        sock.settimeout(None)
        return sock
    except BaseException:
        sock.close()
        raise


def management(name, alias):
    # Resolve the same fixed SSH alias locally, never a text address from the network.
    check(re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]+", alias), "invalid alias")
    cfg = subprocess.check_output(["ssh", "-G", alias], stderr=subprocess.DEVNULL, text=True, timeout=4)
    host = re.search(r"^hostname (\S+)$", cfg, re.M)[1]
    port = int(re.search(r"^port (\d+)$", cfg, re.M)[1])
    with dial(interface(name), host, port) as sock:
        readers = [sock, sys.stdin.buffer]
        while True:
            ready, _, _ = select.select(readers, [], [], 75)
            if not ready:
                return
            if sock in ready:
                data = sock.recv(32768)
                if not data:
                    return
                sys.stdout.buffer.write(data)
                sys.stdout.buffer.flush()
            if sys.stdin.buffer in ready:
                data = os.read(0, 32768)
                if not data:
                    readers.remove(sys.stdin.buffer)
                    sock.shutdown(socket.SHUT_WR)
                else:
                    sock.sendall(data)


def member(lab, name, relay, port, role="D"):
    path = Path.home() / "Library/Application Support/ClusterPilotNode/standby/endpoints.json"
    check(role in ("B", "D") and lab.network.startswith("cp-lab-")
          and json.loads(path.read_bytes())["primary" if role == "B" else "relay"] == relay
          and 1024 <= port < 65536 and port not in (11010, 21776), "expected disposable listener")
    idx = interface(name)
    listener = lab.stack.enter_context(socket.socket())
    listener.bind((LOOP, lab.port()))
    listener.listen(3)
    listener.settimeout(.5)
    done = threading.Event()
    lab.stack.callback(done.set)
    if role == "B":
        lab.primary_stop = done

    def run():
        while not done.is_set():
            try:
                local, _ = listener.accept()
                with local, dial(idx, relay, port) as remote:
                    while not done.is_set():
                        ready, _, _ = select.select([local, remote], [], [], .6)
                        for sender in ready:
                            data = sender.recv(65536)
                            if not data:
                                raise ConnectionError()
                            (remote if sender is local else local).sendall(data)
            except OSError:
                continue

    threading.Thread(target=run, daemon=True).start()
    return f"tcp://{LOOP}:{listener.getsockname()[1]}"


if __name__ == "__main__":
    try:
        management(*sys.argv[1:])
    except Exception:
        raise SystemExit(1) from None
