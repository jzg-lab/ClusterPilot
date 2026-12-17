"""Black-box relay check in a disposable offline Linux systemd container."""
import json
import os
from pathlib import Path
import secrets
import subprocess

HOME = Path("/opt/clusterpilot-relay")
TOOL = HOME/"clusterpilot-relay-maintenance"
UNIT = "clusterpilot-relay.service"
TIMER = "clusterpilot-restore-standby-relay"
LOCAL = "1.1.1.1"
SOURCE = "9.9.9.9"


def check(ok, message):
    if not ok:
        raise RuntimeError(message)


def run(*args, ok=True, data=None):
    p = subprocess.run(args, input=data, capture_output=True, text=True, timeout=120)
    check((p.returncode == 0) == ok, f"unexpected status {p.returncode} for {Path(args[0]).name} {args[1]}")
    return p.stdout


def stopped():
    run("systemctl", "is-active", UNIT, ok=False)
    run("nft", "list", "table", "inet", "cp_standby_d", ok=False)
    check(not Path("/etc/systemd/system", UNIT).exists(), "installed unit retained")
    check(not run("ss", "-Hltn", "sport = :21776"), "listener retained")


def test():
    check(os.geteuid() == 0 and Path("/.dockerenv").is_file()
          and Path("/proc/1/comm").read_text().strip() == "systemd"
          and set(os.listdir("/sys/class/net")) == {"lo"}
          and not run("ip", "route", "show", "default"),
          "requires offline systemd test container")
    check(not (HOME/"local.env").exists(), "use a fresh container")
    stopped()
    # Public-format addresses only exist on loopback in this isolated namespace.
    run("ip", "address", "add", LOCAL+"/32", "dev", "lo")
    os.environ["SSH_CONNECTION"] = f"{SOURCE} 35000 {LOCAL} 22"
    settings = dict(network="cp-trial-"+secrets.token_hex(8), local=LOCAL,
                    origins=dict(A=SOURCE, B="208.67.222.222", C="8.8.8.8", Mac=SOURCE))
    run(TOOL, "prepare", ok=False, data=json.dumps(dict(settings, local="10.1.2.3")))
    run(TOOL, "prepare", data=json.dumps(settings))
    check((HOME/"local.env").stat().st_mode & 0o777 == 0o600, "unsafe environment")
    run(TOOL, "prepare", ok=False, data=json.dumps(settings))
    run(TOOL, "activate")
    run(TOOL, "verify")
    run("systemctl", "is-active", TIMER+".timer")
    run("systemctl", "start", "--wait", TIMER+".service")
    stopped()
    print("pending relay rolled back via service, table and listener gone", flush=True)
    run(TOOL, "activate")
    run(TOOL, "confirm")
    run("systemctl", "is-enabled", UNIT)
    run("systemctl", "is-active", TIMER+".timer", ok=False)
    run("systemctl", "restart", UNIT)
    run(TOOL, "verify")
    run(TOOL, "rollback")
    stopped()
    print("relay activated, confirmed, restarted and removed without a member role", flush=True)


if __name__ == "__main__":
    test()
