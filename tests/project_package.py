"""Black-box check for the project-v1 Linux bundle. Disposable offline systemd container only."""
import argparse
import hashlib
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import pwd
import secrets
import shutil
import sqlite3
import subprocess
import time
import uuid

ROOT = Path("/opt/clusterpilot-project")
LIVE = ROOT / "current"
PENDING = ROOT / "pending.json"
CONFIG = Path("/etc/clusterpilot")
STATE = Path("/var/lib/clusterpilot-agent")
CHAT = STATE / "web-chat.sqlite3"
OWNER = Path("/var/lib/clusterpilot-web/owner.json")
LEDGER = Path("/var/lib/clusterpilot-receipts/BC.sqlite3")
TOOL = "clusterpilot-project-maintenance"
UNITS = ("clusterpilot-controller", "clusterpilot-ui", "clusterpilot-web")


def check(value, reason):
    if not value:
        raise RuntimeError(reason)


def cmd(*args, success=True):
    r = subprocess.run(args, capture_output=True, text=True, timeout=190)
    if (r.returncode == 0) != success:
        print(r.stderr[:800], flush=True)
        raise RuntimeError(f"unexpected exit {r.returncode} for {Path(args[0]).name} {args[1]}")
    if not success and args[1] == "activate":
        print("activation rejected", r.stderr[:240].strip(), flush=True)
    return r.stdout.strip()


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def account(name):
    return pwd.getpwnam(name)


def create(path, text, user="root", group="root", mode=0o640):
    with path.open("x") as f:
        os.fchmod(f.fileno(), mode)
        os.fchown(f.fileno(), account(user).pw_uid, account(group).pw_gid)
        f.write(text)


def setup():
    check(os.geteuid() == 0 and Path("/.dockerenv").is_file()
          and Path("/proc/1/comm").read_text().strip() == "systemd"
          and set(os.listdir("/sys/class/net")) == {"lo"}, "use a disposable offline systemd container")
    for path in (ROOT, CONFIG, STATE, OWNER.parent, LEDGER.parent, Path("/opt/clusterpilot"),
                 Path("/opt/clusterpilot-web"), *[Path("/etc/systemd/system", u+".service") for u in UNITS]):
        check(not os.path.lexists(path), "expected empty installation")
    for name in ("cp-agent", "cp-controller"):
        cmd("useradd", "--system", "--user-group", "--no-create-home", "--shell", "/usr/sbin/nologin", name)
    STATE.mkdir(mode=0o700)
    shutil.chown(STATE, user="cp-agent", group="cp-agent")
    CONFIG.mkdir()
    controller = CONFIG / "controller"
    controller.mkdir()
    tokens = {name: secrets.token_hex(32) for name in ("agent", "inventory", "ui")}
    for name, token in tokens.items():
        create(CONFIG / (name+".token"), token, group="cp-agent")
        if name != "ui":
            create(controller / (name+".token"), token, group="cp-controller")
    create(CONFIG / "web-bind.conf", "CP_WEB_BIND=127.0.0.1\n", mode=0o600)
    settings = dict(listen="127.0.0.1:7410", audit_file="/var/lib/clusterpilot-controller/audit.jsonl",
                    agents={"management": {"token_file": str(controller/"agent.token")}},
                    inventory_token_file=str(controller/"inventory.token"))
    create(controller / "settings.json", json.dumps(settings), group="cp-controller")
    LEDGER.parent.mkdir(mode=0o700)
    with sqlite3.connect(LEDGER) as db:
        db.execute("CREATE TABLE receipts (source TEXT, target TEXT, event TEXT)")
    LEDGER.chmod(0o600)
    return tokens


def fixture(original, label):
    dest = original.with_name(label)
    shutil.copytree(original, dest)
    if label == "broken":
        # Same format, fails at process startup. No test hooks in product binaries.
        shutil.copyfile(dest/"A/bin/clusterpilot", dest/"A/bin/clusterpilot-ui")
    for path in ("A/ui/index.html", "web/public/index.html", "A/pi/clusterpilot.ts"):
        marker = f"// {label}" if path.endswith(".ts") else f"<!-- {label} -->"
        with (dest/path).open("a") as out:
            out.write(f"\n{marker}\n")
    for part in (dest/"A", dest/"web", dest):
        sums = part/"SHA256SUMS"
        files = [file for file in sorted(part.rglob("*")) if file.is_file() and file != sums]
        sums.write_text("".join(f"{sha(file)}  ./{file.relative_to(part)}\n" for file in files))
    return dest


def stage(source):
    pin = sha(source/"SHA256SUMS")
    cmd(source/TOOL, "stage", pin)
    return ROOT/"releases"/pin/TOOL


def request(port, path, token=None, payload=None, expected=200, host=None):
    http = HTTPConnection("127.0.0.1", port, timeout=10)
    headers = {"Host": host or f"127.0.0.1:{port}"}
    if token is not None:
        headers["Authorization"] = "Bearer " + token
    if payload is not None:
        headers.update({"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{port}"})
    try:
        http.request("GET" if payload is None else "POST", path,
                     None if payload is None else json.dumps(payload), headers)
        response = http.getresponse()
        check(response.status == expected, f"unexpected {port}{path} status {response.status}")
        return response.read()
    finally:
        http.close()


def check_version(binary, tokens):
    check(LIVE.resolve() == binary.parent, "active release differs")
    cmd(binary, "verify")
    for unit in UNITS:
        cmd("systemctl", "is-enabled", unit)
        pid = cmd("systemctl", "show", "-p", "MainPID", "--value", unit)
        exe = Path("/proc", pid, "exe").resolve()
        check(exe.is_relative_to(binary.parent), f"different executable running for {unit}")
    check(request(7412, "/") == (binary.parent/"A/ui/index.html").read_bytes(), "UI asset switch failed")
    request(7410, "/v1/nodes", expected=401)
    request(7410, "/v1/nodes", tokens["agent"])
    request(7412, "/api/chat", tokens["agent"], {}, expected=403)
    request(7412, "/api/chat", tokens["ui"], {})
    request(80, "/", host="cluster.aglearn.ai", expected=301)
    check(Path("/opt/clusterpilot/agent/clusterpilot.ts").resolve() == binary.parent/"A/pi/clusterpilot.ts",
          "Pi extension mismatch")


def run(source, pin, wait):
    check(sha(source/"SHA256SUMS") == pin, "wrong fixture digest")
    tokens = setup()
    configs = {p: sha(p) for p in CONFIG.rglob("*") if p.is_file()}
    cmd(source/TOOL, "stage", "0"*64, success=False)
    for attack in ("extra.py", "extra-dir", "symlink"):
        path = source/attack
        if attack == "extra-dir":
            path.mkdir()
        elif attack == "symlink":
            path.symlink_to("A")
        else:
            path.write_text("unexpected")
        cmd(source/TOOL, "stage", pin, success=False)
        path.rmdir() if attack == "extra-dir" else path.unlink()
    first = stage(source)
    check(first == stage(source), "stage replay failed")
    second = stage(fixture(source, "upgrade"))
    broken = stage(fixture(source, "broken"))
    print("stage OK", first.parent.name, second.parent.name, flush=True)
    # A foreign installation must never be adopted or overwritten.
    foreign = Path("/opt/clusterpilot-web")
    foreign.symlink_to("/missing")
    cmd(first, "activate", success=False)
    check(os.readlink(foreign) == "/missing", "foreign path replaced")
    foreign.unlink()
    cmd(first, "activate")
    check_version(first, tokens)
    request(7412, "/api/chat/send", tokens["ui"], {"id": str(uuid.uuid4()), "prompt": "offline"}, expected=400)
    cmd(first, "rollback")
    check(not os.path.lexists(LIVE) and not os.path.lexists(foreign), "first activation rollback incomplete")
    owner = sha(OWNER)
    cmd(first, "activate")
    cmd(first, "confirm")
    cmd(first, "publish")
    check(json.loads(Path("/opt/clusterpilot/owner-receipts.json").read_bytes())["rows"] == [], "bad receipt projection")
    check_version(first, tokens)
    print("first install, explicit rollback, confirm, restricted receipt projection OK", flush=True)
    with sqlite3.connect(CHAT) as db:
        db.execute("INSERT INTO turns(id,prompt,state) VALUES ('trial','temporary','working')")
    cmd(second, "activate", success=False)
    check(not PENDING.exists(), "busy Pi was interrupted")
    with sqlite3.connect(CHAT) as db:
        db.execute("UPDATE turns SET state='done' WHERE id='trial'")
    cmd(broken, "activate", success=False)
    check(not PENDING.exists(), "automatic failure recovery still pending")
    check_version(first, tokens)
    print("busy Pi refused, failed service start rolled back OK", flush=True)
    cmd(second, "activate")
    pending = json.loads(PENDING.read_text())
    cmd(first, "confirm", success=False)
    cmd(second, "timeout", "0"*64)
    check_version(second, tokens)
    cmd(second, "confirm")
    cmd(second, "timeout", pending["nonce"])
    check_version(second, tokens)
    cmd(second, "rollback")
    check_version(first, tokens)
    print("upgrade, stale timer rejection, manual rollback OK", flush=True)
    cmd(second, "activate")
    # Simulate loss of /run and the transient timer at boot. Do not actually
    # reboot the outer host. Unconfirmed units must refuse to start.
    pending = json.loads(PENDING.read_text())
    cmd("systemctl", "stop", "clusterpilot-restore-project-" + pending["nonce"][:24] + ".timer")
    cmd("systemctl", "stop", *UNITS)
    Path("/run/clusterpilot-project-window").unlink()
    cmd("systemctl", "start", *UNITS)
    for unit in UNITS:
        cmd("systemctl", "is-active", unit, success=False)
    cmd(second, "confirm", success=False)
    cmd(second, "rollback")
    check_version(first, tokens)
    print("loss of timer and boot marker kept unconfirmed services stopped, recovery OK", flush=True)
    cmd(second, "activate")
    check_version(second, tokens)
    pending = json.loads(PENDING.read_text())
    timer = "clusterpilot-restore-project-" + pending["nonce"][:24]
    cmd("systemctl", "is-active", timer+".timer")
    start = time.monotonic()
    if not wait:
        cmd("systemctl", "start", timer+".service")
    while PENDING.exists() and time.monotonic() - start < (860 if wait else 95):
        time.sleep(1)
    check(not PENDING.exists(), "protection failed")
    check_version(first, tokens)
    check(sha(OWNER) == owner and all(sha(path) == digest for path, digest in configs.items()),
          "identity or configuration changed")
    with sqlite3.connect(CHAT) as db:
        check(db.execute("SELECT state FROM turns WHERE id='trial'").fetchone() == ("done",), "chat overwritten")
    print("timer recovery, owner, configuration and history OK", "elapsed_s", round(time.monotonic()-start, 2),
          "waited_for_expiry", wait, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path)
    parser.add_argument("manifest_sha256")
    parser.add_argument("--wait-for-expiry", action="store_true")
    args = parser.parse_args()
    run(args.bundle, args.manifest_sha256, args.wait_for_expiry)
