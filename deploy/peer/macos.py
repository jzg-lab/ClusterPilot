"""Upgrade the existing per-user Mac read-only service. Does not touch the network client."""
import json
import os
import plistlib
import shutil
import subprocess
import sys
import time
from pathlib import Path

HOME = Path.home()
BASE = HOME / "Library/Application Support/ClusterPilotNode"
DIR = BASE / "rust-v1"
LABEL = "org.clusterpilot.node"
PLIST = HOME / ("Library/LaunchAgents/" + LABEL + ".plist")
DOMAIN = "gui/" + str(os.getuid())
TARGET = DOMAIN + "/" + LABEL
BACKUP = DIR / "previous.plist"
WATCH = "org.clusterpilot.node.deployment-check"


def verify(ok, message):
    if not ok:
        raise RuntimeError(message)


def ctl(*args, required=True):
    return subprocess.run(["/bin/launchctl", *args], check=required, timeout=20,
                          capture_output=True).stdout


def switch(data, directory=DIR):
    nxt = directory / "switch.plist"
    nxt.write_bytes(data)
    nxt.chmod(0o600)
    os.replace(nxt, PLIST)
    ctl("bootout", TARGET, required=False)
    for _ in range(40):
        if not ctl("print", TARGET, required=False):
            break
        time.sleep(0.25)
    ctl("bootstrap", DOMAIN, str(PLIST))
    time.sleep(2)
    verify(b"state = running" in ctl("print", TARGET), "node did not start")


def revert():
    if PLIST.read_bytes() != BACKUP.read_bytes():
        verify(PLIST.read_bytes() == (DIR / "next.plist").read_bytes(), "another release is in use")
        switch(BACKUP.read_bytes())
    elif not ctl("print", TARGET, required=False):
        ctl("bootstrap", DOMAIN, str(PLIST))
    print("previous node restored")


def activate(binary):
    verify(b"state = running" in ctl("print", TARGET), "no active legacy node")
    original = plistlib.loads(PLIST.read_bytes())
    verify(original.get("Label") == LABEL and original["ProgramArguments"] ==
           [str(BASE / "clusterpilot"), "node", str(BASE / "settings.json")], "unexpected launch agent")
    cfg = json.loads((BASE / "settings.json").read_text())
    verify(set(cfg) == {"listen", "cert_file", "key_file", "token_file", "audit_file"}, "unexpected config")
    verify(not Path(cfg["audit_file"]+".policy").exists(), "already versioned")
    subprocess.run(["/usr/bin/codesign", "--verify", str(binary)], check=True)
    DIR.mkdir(mode=0o700)
    shutil.copyfile(PLIST, BACKUP)
    (DIR / "clusterpilot-node").write_bytes(binary.read_bytes())
    (DIR / "clusterpilot-node").chmod(0o700)
    cfg.update(node="Mac", version=1,
               callers=[dict(source="A", agent="controller", token_file=cfg.pop("token_file"),
                             read_hostname=True, read_resources=True)])
    (DIR / "settings.json").write_text(json.dumps(cfg))
    original["ProgramArguments"] = [str(DIR / "clusterpilot-node"), str(DIR / "settings.json")]
    (DIR / "next.plist").write_bytes(plistlib.dumps(original))
    shutil.copyfile(Path(__file__).resolve(), DIR / "macos.py")
    ctl("submit", "-l", WATCH, "--", "/usr/bin/python3", "-B", str(DIR / "macos.py"), "watch")
    for _ in range(60):
        if (DIR / "armed").is_file():
            break
        time.sleep(0.25)
    verify((DIR / "armed").is_file(), "rollback watchdog did not start")
    try:
        switch((DIR / "next.plist").read_bytes())
        print("node running, confirm within 12 minutes")
    except Exception:
        revert()
        raise


if __name__ == "__main__":
    os.umask(0o077)
    operation = sys.argv[1]
    if operation == "watch":
        (DIR / "armed").touch()
        for _ in range(720):
            if (DIR / "confirmed").is_file():
                break
            time.sleep(1)
        else:
            revert()
    elif operation == "activate":
        activate(Path(sys.argv[2]).resolve())
    elif operation == "confirm":
        verify(PLIST.read_bytes() == (DIR / "next.plist").read_bytes(), "previous version active")
        verify(b"state = running" in ctl("print", TARGET), "inactive node")
        (DIR / "confirmed").touch()
        print("confirmed Mac")
    elif operation == "rollback":
        revert()
    else:
        raise SystemExit("use activate BINARY | confirm | rollback")
