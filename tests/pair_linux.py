"""Exercise a real web-issued installer in two disposable Linux namespaces.

Run only inside an isolated Linux VM. See docs/operations/node-install.md.
"""
import hashlib
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import time
from contextlib import ExitStack

from node_package import check, command, ip, isolated


def main(bundle, pin, pair, web):
    check(sys.platform == "linux" and os.geteuid() == 0, "requires a disposable Linux VM")
    check(hashlib.sha256(bundle.read_bytes()).hexdigest() == (bundle.parent / "SHA256SUMS").read_text().split()[0],
          "incorrect bundle")
    with tempfile.TemporaryDirectory() as tmp, ExitStack() as stack:
        base = Path(tmp)
        tag = "cp" + secrets.token_hex(3)
        bridge = tag + "sw"
        ip("netns", "add", bridge)
        stack.callback(ip, "netns", "del", bridge)
        ip("-n", bridge, "link", "add", "uplink", "type", "bridge")
        ip("-n", bridge, "link", "set", "uplink", "up")
        first, other = [isolated(stack, tag + str(i), "192.168.86." + str(i), bridge) for i in (1, 2)]
        # Both installations and the gateway run as the unprivileged VM user.
        uid, gid = int(os.environ["SUDO_UID"]), int(os.environ["SUDO_GID"])
        user = ["setpriv", "--reuid", str(uid), "--regid", str(gid), "--clear-groups"]
        first.extend(user)
        other.extend(user)
        state = base / "state"
        state.mkdir(mode=0o700)
        for folder in (base, state):
            os.chown(folder, uid, gid)
        manager = base / "manager"
        cp = manager / "cpilot"
        command([*first, bundle.parent / "clusterpilot-node/cpilot", "install", manager, pin])
        command([*first, cp, "create", tag, "manager", "studio", "10.213.54.1",
                 "192.168.86.1:21110", base / "owner"])
        stack.callback(command, [*first, cp, "stop"])
        command([*first, cp, "start"])
        sock = base / "pair.sock"
        (base / "linux-amd64.tar.gz").symlink_to(bundle)
        (base / "pair.json").write_text(json.dumps(dict(Socket=str(sock), Pin=pin,
            SHA256=hashlib.sha256(bundle.read_bytes()).hexdigest())))
        broker = subprocess.Popen([*first, pair, manager, state, sock])
        stack.callback(broker.wait)
        stack.callback(broker.terminate)
        for _ in range(100):
            if sock.exists() or broker.poll() is not None:
                break
            time.sleep(.1)
        check(sock.exists(), "pairing service did not start")
        subprocess.run([*other, "env", "CP_PAIR_FIXTURE=" + tmp, web, "-test.v",
                        "-test.run", "^TestPairLinux$", "-test.timeout=7m"], check=True)
        members = json.loads(command([*first, cp, "members"]))["members"]
        new, = (m for name, m in members.items() if name != "manager")
        check(not any(new[k] for k in ("contact", "publisher", "manager")), "unexpected privilege")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(), sys.argv[2], Path(sys.argv[3]).resolve(), Path(sys.argv[4]).resolve())
