"""Single upgrade of the existing Mac node from policy 1 to the project reader.

The new executable and recovery material stay outside the checkout. Rollback
keeps the audit and raises the policy floor to 3 with the original grants.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import time

from macos import BASE, DIR as PREV, PLIST, TARGET, ctl, switch, verify

HERE = BASE / "rust-v2"
PROGRAM = "clusterpilot-node"
WATCH = "org.clusterpilot.node.project-check"
ORIGINAL = "8cfc8d4589575bb6dcddb6811feb1685ec7a57db6bc110880689c60ea47b1844"


def config(path):
    return json.loads(path.read_text())


def floor():
    return config(Path(config(PREV / "settings.json")["audit_file"] + ".policy"))["version"]


def running():
    return b"state = running" in ctl("print", TARGET, required=False)


def original():
    path = PREV / PROGRAM
    verify(not path.is_symlink() and hashlib.sha256(path.read_bytes()).hexdigest() == ORIGINAL,
           "review updated previous node")
    old = config(PREV / "settings.json")
    verify(old.get("node") == "Mac" and old.get("version") == 1 and not old.get("projects")
           and len(old["callers"]) == 1, "review current policy")
    caller = old["callers"][0]
    verify(caller["source"] == "A" and caller["agent"] == "controller"
           and not caller.get("read_projects"), "unexpected caller")
    return old


def stage(binary, checkout):
    verify(floor() == 1 and running(), "expected active version 1")
    old = original()
    plist = plistlib.loads(PLIST.read_bytes())
    verify(plist["ProgramArguments"] == [str(PREV / PROGRAM), str(PREV / "settings.json")],
           "unexpected previous launch agent")
    verify(checkout.name == "ClusterPilot" and (checkout / ".git").is_dir()
           and not (checkout / ".git").is_symlink()
           and (checkout / ".git/HEAD").is_file(), "expected the approved project")
    subprocess.run(["/usr/bin/codesign", "--verify", str(binary)], check=True)
    HERE.mkdir(mode=0o700)
    shutil.copyfile(binary, HERE / PROGRAM)
    (HERE / PROGRAM).chmod(0o700)
    shutil.copyfile(PLIST, HERE / "previous.plist")
    for name in ("macos.py", "project_mac.py"):
        shutil.copyfile(Path(__file__).with_name(name), HERE / name)
    old["version"] = 3
    (HERE / "restore.json").write_text(json.dumps(old))
    plist["ProgramArguments"] = [str(PREV / PROGRAM), str(HERE / "restore.json")]
    (HERE / "restore.plist").write_bytes(plistlib.dumps(plist))
    old.update(version=2, projects={"ClusterPilot": str(checkout)})
    old["callers"][0]["read_projects"] = ["ClusterPilot"]
    (HERE / "settings.json").write_text(json.dumps(old))
    plist["ProgramArguments"] = [str(HERE / PROGRAM), str(HERE / "settings.json")]
    (HERE / "next.plist").write_bytes(plistlib.dumps(plist))
    print("staged Mac project, policy 2")


def rollback():
    saved = (HERE / "restore.plist").read_bytes()
    live = PLIST.read_bytes()
    if live == saved and running() and floor() == 3:
        return
    if live == (HERE / "previous.plist").read_bytes() and running() and floor() == 1:
        return
    verify(live in (saved, (HERE / "next.plist").read_bytes()) and floor() in (1, 2, 3),
           "different Mac release active")
    verify(dict(original(), version=3) == config(HERE / "restore.json"), "restore grants differ")
    switch(saved, HERE)
    verify(floor() == 3, "check recovery policy")
    print("restored prior grants with version 3")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("stage", "activate", "confirm", "rollback", "watch"))
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--checkout", type=Path)
    args = parser.parse_args()
    os.umask(0o077)
    if args.action == "stage":
        if not args.binary or not args.checkout:
            parser.error("supply --binary and --checkout")
        stage(args.binary.resolve(strict=True), args.checkout.resolve(strict=True))
    elif args.action == "activate":
        verify(PLIST.read_bytes() == (HERE / "previous.plist").read_bytes() and floor() == 1
               and running() and not (HERE / "armed").exists(), "different Mac release active")
        verify(dict(original(), version=3) == config(HERE / "restore.json"), "original grants changed")
        ctl("submit", "-l", WATCH, "--", "/usr/bin/python3", "-B", str(HERE / "project_mac.py"), "watch")
        for _ in range(60):
            if (HERE / "armed").exists():
                break
            time.sleep(0.25)
        verify((HERE / "armed").is_file(), "rollback watchdog did not start")
        try:
            switch((HERE / "next.plist").read_bytes(), HERE)
            verify(floor() == 2, "new policy missing")
        except Exception:
            rollback()
            raise
        print("Mac activated, confirm within 12 minutes")
    elif args.action == "watch":
        (HERE / "armed").touch()
        for _ in range(720):
            if (HERE / "confirmed").is_file():
                return
            time.sleep(1)
        rollback()
    elif args.action == "confirm":
        verify(PLIST.read_bytes() == (HERE / "next.plist").read_bytes()
               and running() and floor() == 2, "unconfirmed Mac release")
        (HERE / "confirmed").touch()
        print("confirmed Mac policy 2")
    else:
        rollback()


if __name__ == "__main__":
    main()
