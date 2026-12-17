"""Upgrade a real legacy relay connector in an empty, offline systemd container."""
from contextlib import ExitStack
import base64
import json
import os
from pathlib import Path
import secrets
import subprocess
import time

from relay_package import check, run, TOOL, HOME, LOCAL, SOURCE, stopped

DIR = Path("/opt/clusterpilot-standby")
BINARY = DIR/"clusterpilot-standby"
PRIMARY = "8.8.8.8"
UNIT = "clusterpilot-standby.service"
SYSTEM = Path("/etc/systemd/system")/UNIT
TIMER = "clusterpilot-restore-standby-c.timer"


def status():
    return json.loads(run(BINARY, "C", "verify").split(" ", 1)[1])


def wait_for(predicate):
    for _ in range(25):
        if predicate():
            return
        time.sleep(.5)
    raise RuntimeError("expected connector status not reached")


def peers(stack, network):
    # All public-format fixture addresses are local to the offline container.
    env = dict(os.environ, ET_NETWORK_SECRET=secrets.token_hex(32))
    for role, rpc, addr, arguments in [
        ("B", "17453", "10.74.55.2/24", ["--listeners", f"tcp://{PRIMARY}:11010"]),
        ("C", "17458", "10.74.55.3/24", ["--no-listener", "--peers", f"tcp://{PRIMARY}:11010"]),
    ]:
        key = base64.b64encode(secrets.token_bytes(32)).decode()
        args = [HOME/"easytier-core", "--instance-name", role, "--hostname", role, "--ipv4", addr,
                "--network-name", network, "--secure-mode", "true", "--private-mode", "true",
                "--no-tun", "--disable-p2p", "--disable-upnp", "--disable-ipv6",
                "--disable-tcp-hole-punching", "--disable-udp-hole-punching",
                "--stun-servers", "--stun-servers-v6", "--accept-dns", "false",
                "--rpc-portal", "127.0.0.1:"+rpc, *arguments]
        proc = stack.enter_context(subprocess.Popen(args, cwd=DIR, stdin=subprocess.DEVNULL,
                                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                                   env=dict(env, ET_LOCAL_PRIVATE_KEY=key)))
        stack.callback(proc.terminate)
        time.sleep(2)
        check(proc.poll() is None, "test peer exited")


def exercise():
    check(os.geteuid() == 0 and Path("/.dockerenv").is_file()
          and Path("/proc/1/comm").read_text().strip() == "systemd"
          and set(os.listdir("/sys/class/net")) == {"lo"} and not run("ip", "route", "show", "default"),
          "requires disposable offline container")
    check(not SYSTEM.exists() and not (DIR/"endpoints.json").exists(), "expected clean service")
    network = "cp-lab-"+secrets.token_hex(6)
    run("ip", "address", "add", LOCAL+"/32", "dev", "lo")
    os.environ["SSH_CONNECTION"] = f"{SOURCE} 35000 {LOCAL} 22"
    settings = dict(network=network, local=LOCAL,
                    origins=dict(A=SOURCE, B="208.67.222.222", C=PRIMARY, Mac=SOURCE))
    run(TOOL, "prepare", data=json.dumps(settings))
    run(TOOL, "activate")
    run(TOOL, "confirm")
    for ip in (SOURCE, PRIMARY):
        run("ip", "address", "add", ip+"/32", "dev", "lo")
    run("ip", "route", "replace", "local", LOCAL+"/32", "dev", "lo", "src", SOURCE, "table", "local")
    with ExitStack() as stack:
        peers(stack, network)
        config = json.dumps(dict(role="C", primary=PRIMARY, relay=LOCAL))
        old = ["/usr/bin/python3", "-B", DIR/"standby_peer.py", "C"]
        run(*old, "prepare", data=config)
        wait_for(lambda: status()["original_up"] == 1)
        run(*old, "attach")
        wait_for(lambda: status()["relay_seen"] and status()["transport_up"])
        run(*old, "confirm")
        previous = SYSTEM.read_bytes()
        print("legacy unit verified, both paths connected", flush=True)
        run(BINARY, "C", "migrate")
        check(b"python" not in SYSTEM.read_bytes(), "legacy runtime still active")
        run("systemctl", "is-active", UNIT)
        run(BINARY, "C", "rollback-migration")
        check(SYSTEM.read_bytes() == previous, "rollback differs")
        check(status()["original_up"] == 1 and status()["relay_seen"], "lost route on rollback")
        print("rollback restored exact previous unit", flush=True)
        run(BINARY, "C", "migrate")
        run("systemctl", "stop", "clusterpilot-relay.service")
        wait_for(lambda: not status()["transport_up"])
        run(BINARY, "C", "confirm", ok=False)
        run("systemctl", "is-active", TIMER)
        check((DIR/"migration.previous").read_bytes() == previous, "backup lost during outage")
        check(status()["original_up"] == 1, "lost original path during outage")
        run("systemctl", "start", "clusterpilot-relay.service")
        wait_for(lambda: status()["relay_seen"] and status()["transport_up"])
        print("relay outage blocked confirmation, rollback remained armed until recovery", flush=True)
        run(BINARY, "C", "confirm")
        run("systemctl", "is-active", TIMER, ok=False)
        check(not (DIR/"migration.previous").exists(), "backup retained after confirm")
        for file in ("standby_peer.py", "release.py"):
            (DIR/file).unlink()
        run("systemctl", "restart", UNIT)
        state = status()
        check(state["original_up"] == 1 and state["relay_seen"], "migration lost path")
        run(BINARY, "C", "rollback")
        state = status()
        check(state["original_up"] == 1 and not state["configured"], "original path changed")
        print("Rust confirmation, restart without legacy scripts and standalone removal OK", flush=True)
    run(TOOL, "rollback")
    stopped()


if __name__ == "__main__":
    exercise()
