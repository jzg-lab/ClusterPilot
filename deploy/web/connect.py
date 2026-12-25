# The verified launcher provides HOST, PIN and ARCHIVE_SHA. No bearer in argv.
import fcntl
import getpass
import hashlib
import http.client
import io
import json
import os
from pathlib import Path
import platform
import secrets
import subprocess
import sys
import tarfile
import tempfile
import time

os.umask(0o077)
home = Path.home()
root = home / "ClusterPilot"
stage = home / ".clusterpilot-pair"
pending = stage / "pending.json"
new = stage / "node"


def check(ok, message):
    if not ok:
        sys.exit("ClusterPilot · " + message)


def exchange(secret, op, **params):
    c = http.client.HTTPSConnection(HOST, timeout=60)
    try:
        c.request("POST", "/pair/v1/device", json.dumps(dict(op=op, **params)),
                  {"Content-Type": "application/json", "Authorization": "Bearer " + secret})
        r = c.getresponse()
        if r.status == 503:
            raise ConnectionError()
        if r.status == 409 and op == "poll" and pending.exists() and not root.exists():
            # Keep an interrupted install private. A new invitation must use a fresh identity.
            archive = stage.with_name(".clusterpilot-inactive-" + secrets.token_hex(8))
            stage.rename(archive)
            sys.exit("配对已取消或到期，未接入。原文件保留在 " + str(archive) + "。请重新生成邀请。")
        check(r.status == 200, "配对已结束或信息不符，请在网页上查看状态。")
        if op == "download":
            archive = r.read((64 << 20) + 1)
            check(len(archive) <= 64 << 20 and hashlib.sha256(archive).hexdigest() == ARCHIVE_SHA,
                  "安装包校验失败，未执行安装。")
            return archive
        return json.loads(r.read((4 << 20) + 2048))
    finally:
        c.close()


def run(program, *args):
    out = subprocess.run([program, *args], stdout=subprocess.PIPE, stdin=subprocess.DEVNULL, timeout=90, check=True)
    return json.loads(out.stdout)


def save(state):
    with tempfile.NamedTemporaryFile("w", dir=stage, delete=False) as f:
        json.dump(state, f)
        f.flush()
        os.fsync(f.fileno())
    os.replace(f.name, pending)


def install(key):
    print("正在验证 Linux 安装包…", flush=True)
    archive = exchange(key, "download")
    with tempfile.TemporaryDirectory(dir=stage) as tmp:
        files = Path(tmp)
        with tarfile.open(fileobj=io.BytesIO(archive), mode="r:gz") as bundle:
            for name in ("cpilot", "clusterpilot-network", "easytier-core", "easytier-cli",
                         "release.json", "NOTICE.txt", "GUIDE.txt"):
                entry = bundle.getmember("clusterpilot-node/" + name)
                check(entry.isfile() and entry.size < 128 << 20, "安装包格式不符。")
                (files / name).write_bytes(bundle.extractfile(entry).read())
                if "." not in name:
                    (files / name).chmod(0o700)
        check(run(files / "cpilot", "install", new, PIN)["state"] == "installed", "安装没有完成。")
    check(run(new / "cpilot", "doctor")["bundle_verified"], "发布签名核验失败。")


def connect():
    check(platform.system() == "Linux" and platform.machine() == "x86_64" and sys.version_info >= (3, 9),
          "目前支持 Linux x86_64 和 Python 3.9 以上版本。")
    check(not root.is_symlink() and (not root.exists() or pending.exists()), "已有 ~/ClusterPilot，未覆盖。")
    stage.mkdir(mode=0o700, exist_ok=True)
    check(not stage.is_symlink() and stage.stat().st_uid == os.getuid() and not stage.stat().st_mode & 0o077,
          "配对目录需要仅当前用户可访问。")
    lock = os.open(stage, os.O_RDONLY)
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    if pending.exists():
        state = json.loads(pending.read_text())
        check(state["host"] == HOST and state["signer"] == PIN, "另有未完成的安装，本次未修改。")
        print("继续上次配对…", flush=True)
    else:
        check(not new.exists() and not root.exists(), "发现已有安装，未覆盖。")
        code = (getpass.getpass("粘贴一次性配对码（不回显）：") if sys.stdin.isatty() else sys.stdin.readline()).strip()
        check(len(code) == 32 and all(c in "0123456789abcdef" for c in code), "请复制完整配对码。")
        key = secrets.token_hex(16)
        state = exchange(code, "claim", reply_digest=hashlib.sha256(key.encode()).hexdigest())
        state.update(host=HOST, signer=PIN, key=key)
        save(state)
    key = state["key"]
    result = exchange(key, "poll")
    if result["phase"] == "claimed":
        if not new.exists():
            install(key)
        if "fingerprint" not in state:
            if (new / "device").exists():
                status = run(new / "cpilot", "status")
                check(status["state"] == "pending_approval" and status["device"] == state["id"]
                      and status["network_pin"] == state["pin"], "发现另一份身份，已停止。")
                app = run(new / "cpilot", "reissue")
            else:
                app = run(new / "cpilot", "join", state["pin"], state["id"], "unassigned", state["address"])
            state["fingerprint"] = app["fingerprint"]
            save(state)
        result = exchange(key, "submit", fingerprint=state["fingerprint"],
                          application=json.loads((new / "device/application.json").read_bytes()))
    print("请在网页核对这台服务器的指纹，再点确认连接。\n" + state["fingerprint"], flush=True)
    while result["phase"] in ("review", "approving"):
        time.sleep(3)
        result = exchange(key, "poll")
    if result["phase"] == "approved" and new.exists():
        check(not new.is_symlink(), "安装目录已变化。")
        if run(new / "cpilot", "status")["state"] == "pending_approval":
            with tempfile.NamedTemporaryFile("w", dir=stage) as f:
                json.dump(result["history"], f)
                f.flush()
                run(new / "cpilot", "accept", f.name, result["head"])
        check(not os.path.lexists(root), "已有 ~/ClusterPilot，未覆盖。")
        new.rename(root)
    check(root.is_dir() and result["phase"] in ("approved", "connected"), "尚未完成配对。")
    pilot = root / "cpilot"
    status = run(pilot, "status")
    check(status["device"] == state["id"] and status["network_pin"] == state["pin"], "设备身份不符，未启动。")
    if not status.get("running"):
        run(pilot, "start")
    print("已批准，正在核对双向连接…", flush=True)
    for attempt in range(15):
        try:
            proof = subprocess.run([pilot, "verify", state["manager"]], capture_output=True, timeout=30)
            if not proof.returncode:
                v = json.loads(proof.stdout)
                if v["state"] == "connected" and v["both_credentials_observed"]:
                    if exchange(key, "finish", head=v["head"]["digest"])["phase"] == "connected":
                        pending.unlink()
                        if not any(stage.iterdir()):
                            stage.rmdir()
                        print("已连接。仅加入管理网络，未开启自检或业务访问。")
                        return
        except ConnectionError:
            pass
        time.sleep(2)
    sys.exit("已获批准，暂未验证连通。请检查联系点，再运行原命令继续。")


try:
    connect()
except (OSError, ValueError, KeyError, http.client.HTTPException, subprocess.SubprocessError, tarfile.TarError):
    sys.exit("未完成配对。请检查网络和网页状态，再运行原命令继续。")
