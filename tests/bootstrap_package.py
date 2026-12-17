"""Test the real forced-command and executor in a disposable offline systemd container."""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import secrets
import pwd
import shutil
import socket
import subprocess
import sys

from easytier_lab import Lab, check, wait_for
from easytier_linux_lab import NamespaceLab, command

BASE = Path("/opt/bootstrap-trial")
KIT = Path(__file__).resolve().parent
NODE = "trial"
NAME = "trial.cp.invalid"
TARGET = BASE / NODE
MEMBER = Path("/var/lib/clusterpilot-members") / NODE
API = ("ip", "netns", "exec", "cp-bootstrap-control")
UNDERLAY = "192.0.2.2"
OWNER = "192.0.2.1"
DEVICE = "10.245.77.2"


def call(port, path, credential, expected, *, post=False):
    # The client has the API credential only. Never pass any secrets on argv.
    probe = """import http.client, json, sys
token = sys.stdin.read()
conn = http.client.HTTPConnection("127.0.0.1", int(sys.argv[1]), timeout=180)
conn.request(sys.argv[2], sys.argv[3], headers={"Authorization": "Bearer "+token})
r = conn.getresponse()
print(json.dumps([r.status, json.loads(r.read())]))
"""
    reply = subprocess.run([*API, sys.executable, "-B", "-c", probe, str(port),
                            "POST" if post else "GET", path],
                           input=credential, text=True, capture_output=True, timeout=205)
    if reply.returncode:
        raise ConnectionError("local API unavailable")
    status, item = json.loads(reply.stdout)
    check(status == expected, f"{path} HTTP {status}: {item.get('error')}")
    return item


def setup_lab(stack):
    check(os.geteuid() == 0 and Path("/.dockerenv").exists()
          and Path("/proc/1/comm").read_text().strip() == "systemd"
          and set(os.listdir("/sys/class/net")) == {"lo"}, "requires offline systemd container")
    for path in (BASE, MEMBER.parent, "/etc/clusterpilot", "/opt/clusterpilot", "/opt/clusterpilot-member", "/etc/clusterpilot-member",
                 "/var/lib/clusterpilot-bootstrap"):
        check(not os.path.lexists(path), "requires a fresh container")
    BASE.mkdir()
    for account in ("cp-executor", "cp-controller"):
        command("useradd", "--system", "--user-group", "--no-create-home",
                "--shell", "/usr/sbin/nologin", account)
    MEMBER.parent.mkdir()
    shutil.chown(MEMBER.parent, "cp-executor", "cp-controller")
    MEMBER.parent.chmod(0o2750)
    command("ip", "netns", "add", API[-1])
    command("ip", "link", "add", "test0", "type", "veth", "peer", "name", "test1", "netns", API[-1])
    command("ip", "addr", "add", UNDERLAY+"/30", "dev", "test0")
    command("ip", "link", "set", "test0", "up")
    command(*API, "ip", "addr", "add", OWNER+"/30", "dev", "test1")
    for link in ("lo", "test1"):
        command(*API, "ip", "link", "set", link, "up")
    with open("/etc/hosts", "a") as hosts:
        hosts.write(f"\n{DEVICE} {NAME}\n")
    os.environ["EASYTIER_BIN"] = str(KIT)
    # Reuse the normal namespace lab start/credential code with one custom edge.
    lab = NamespaceLab.__new__(NamespaceLab)
    Lab.__init__(lab, stack, BASE, nodes=("B", "C"))
    lab.scope = lab.ns = {"B": API[-1]}
    lab.url["B"] = f"tcp://{OWNER}:11010"
    lab.start("B", auto=False, member_file=BASE/"members.json")
    return lab


def prepare(lab):
    command("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", BASE/"host")
    command(KIT/"clusterpilot-prepare", "--directory", TARGET, "--bin-dir", KIT, "--name", NAME,
            "--public-ip", UNDERLAY, "--controller-public-ip", OWNER,
            "--controller-ip", lab.ip["B"], "--private-ip", DEVICE+"/24", "--peer-ip", OWNER,
            "--network", lab.network, "--ssh-host-key", BASE/"host.pub",
            input=lab.credential("C").encode())
    for name in ("identity", "known_hosts", "bundle.tar.gz"):
        meta = (TARGET/name).stat()
        check(meta.st_mode & 0o777 == 0o440 and meta.st_uid == 0, "wrong executor input mode")
    # AuthorizedKeysFile is under a root-owned directory in the disposable container.
    try:
        pwd.getpwnam("sshd")
    except KeyError:
        command("useradd", "--system", "--no-create-home", "--shell", "/usr/sbin/nologin", "sshd")
    Path("/run/sshd").mkdir(exist_ok=True)
    cfg = BASE/"sshd_config"
    cfg.write_text(f"""HostKey {BASE}/host
AuthorizedKeysFile {TARGET}/authorized_key
UsePAM yes
AuthenticationMethods publickey
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitRootLogin forced-commands-only
DisableForwarding yes
PidFile {BASE}/sshd.pid
""")
    command("/usr/sbin/sshd", "-t", "-f", cfg)
    Lab.spawn(lab, "sshd", ["/usr/sbin/sshd", "-D", "-f", str(cfg)])

    def listening():
        with socket.create_connection((UNDERLAY, 22), timeout=2) as sock:
            return sock.recv(4) == b"SSH-"
    wait_for("isolated sshd", listening, 15)


def check_scratch():
    check(not list(Path("/opt").glob(".clusterpilot-bootstrap.*"))
          and not list(Path("/tmp").glob("tmp.*/bundle"))
          and not list(Path("/tmp").glob("tmp.*/node/credential.env")), "private scratch retained")


def check_enrollment():
    executor = Path("/etc/clusterpilot/executor")
    executor.mkdir(parents=True)
    state = Path("/var/lib/clusterpilot-executor")
    destination = Path("/opt/clusterpilot/bin")
    destination.mkdir(parents=True)
    unit = "clusterpilot-executor.service"
    system = Path("/etc/systemd/system")
    shutil.copy(KIT/"clusterpilot-executor", destination)
    shutil.copy(KIT/unit, system)
    override = system/(unit+".d")
    override.mkdir()
    (override/"trial.conf").write_text(
        f"[Service]\nNetworkNamespacePath=/run/netns/{API[-1]}\nIPAddressAllow={UNDERLAY} {DEVICE}\n")
    command("systemctl", "daemon-reload")
    token = secrets.token_hex(32)
    (executor/"token").write_text(token)
    cfg = dict(listen="127.0.0.1:7413", agent="management",
               audit_file=str(state/"audit"), token_file=str(executor/"token"),
               bootstrap_nodes=[NODE], targets={NODE: json.loads((TARGET/"target.json").read_bytes())})
    (executor/"settings.json").write_text(json.dumps(cfg))
    for path in (executor/"settings.json", executor/"token"):
        shutil.chown(path, "root", "cp-executor")
        path.chmod(0o640)
    command("systemctl", "start", unit)
    command("systemctl", "is-active", unit)
    path = f"/v1/nodes/{NODE}/bootstrap"
    wait_for("executor ready", lambda: call(7413, path, "wrong", 401, post=True))
    call(7413, "/v1/nodes/unknown/bootstrap", token, 403, post=True)
    check(not MEMBER.exists(), "premature registration")
    first = call(7413, path, token, 200, post=True)
    check(first["result"] == "joined" and first["hostname"] == socket.gethostname(), "incorrect enrollment")
    check_scratch()
    enrollment = MEMBER.read_bytes()
    check(json.loads(enrollment)["request_id"] == first["request_id"], "lost original request")
    check(MEMBER.stat().st_mode & 0o777 == 0o640, "wrong member mode")
    for unit in ("clusterpilot-member-node", "clusterpilot-member-mesh"):
        command("systemctl", "is-active", unit)
        command("systemctl", "is-enabled", unit)
    check(MEMBER.stat().st_gid == pwd.getpwnam("cp-controller").pw_gid, "wrong member group")
    for private in (TARGET/"identity", TARGET/"bundle.tar.gz", executor/"token"):
        denied = subprocess.run(["runuser", "-u", "cp-controller", "--", "test", "-r", private],
                                capture_output=True, timeout=5)
        check(denied.returncode == 1, "controller can access bootstrap material")
    print("installed, private host verified", first["request_id"], flush=True)
    # Registration must be idempotent even when provisioning inputs are no longer available.
    (TARGET/"identity").rename(TARGET/"disabled")
    second = call(7413, path, token, 200, post=True)
    check(second["result"] == "already_joined" and MEMBER.read_bytes() == enrollment,
          "repeated setup modified membership")
    command("systemctl", "restart", unit)
    third = wait_for("restarted executor", lambda: call(7413, path, token, 200, post=True))
    check(third["result"] == "already_joined" and MEMBER.read_bytes() == enrollment,
          "restarting executor lost membership")
    attempts = [json.loads(row) for row in (state/"audit").read_text().splitlines()]
    check([event["result"] for event in attempts] ==
          ["unauthenticated", "forbidden", "joined", "already_joined", "already_joined"],
          "incorrect executor audit")
    print("replay without bootstrap identity", second["request_id"], flush=True)


def check_read(lab):
    token = secrets.token_hex(32)
    account = "cp-controller"
    scope = Path("/var/lib/clusterpilot-controller")
    scope.mkdir()
    shutil.chown(scope, account, account)
    (scope/"management").write_text(token)
    for name in ("node.token", "tls.pem"):
        shutil.copy(TARGET/name, scope/name)
    settings = dict(listen="127.0.0.1:7410", audit_file=str(scope/"reads"),
                    agents={"management": dict(token_file=str(scope/"management"), nodes=[NODE])},
                    nodes={NODE: dict(endpoint=f"https://{NAME}:7411", ca_file=str(scope/"tls.pem"),
                                      token_file=str(scope/"node.token"), private_ip=DEVICE,
                                      membership_file=str(MEMBER))})
    (scope/"settings").write_text(json.dumps(settings))
    for file in scope.iterdir():
        shutil.chown(file, account, account)
        file.chmod(0o600)
    Lab.spawn(lab, "controller", [*API, "runuser", "-u", account, "--", str(KIT/"clusterpilot"),
                                   "controller", str(scope/"settings")])
    path = f"/v1/nodes/{NODE}/hostname"
    wait_for("controller ready", lambda: call(7410, path, "wrong", 401))
    result = call(7410, path, token, 200)
    check(result["hostname"] == socket.gethostname(), "unexpected private hostname")
    for audit in (scope/"reads", Path("/var/lib/clusterpilot-member-node/audit.jsonl")):
        check(sum(json.loads(line).get("request_id") == result["request_id"]
                  for line in audit.read_text().splitlines()) == 1, "read audit mismatch")
    print("first authorized read", result["request_id"], flush=True)


if __name__ == "__main__":
    with ExitStack() as stack:
        lab = setup_lab(stack)
        prepare(lab)
        check_enrollment()
        check_read(lab)
        check_scratch()
