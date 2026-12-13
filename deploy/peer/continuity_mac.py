"""Swap only the approved Mac node executable. Reuse the exact v2 settings and policy floor."""

import argparse
import hashlib
import json
import os
import plistlib
import shutil
import subprocess
from pathlib import Path

from macos import BASE, PLIST, TARGET, ctl, switch, verify

OLD = BASE / "rust-v2"
HERE = BASE / "rust-v3"
NAME = "clusterpilot-node"
ORIGINAL = "aa6285da39a59894e13fdf23a455ba91b43b0201b6351c7201a6e7e0d7b14205"


def verify_config():
    cfg = json.loads((OLD / "settings.json").read_bytes())
    policy = json.loads(Path(cfg["audit_file"] + ".policy").read_bytes())
    verify(
        cfg["node"] == "Mac" and cfg["version"] == policy["version"] == 2 and len(cfg["callers"]) == 1,
        "review updated policy",
    )
    verify(hashlib.sha256((OLD / NAME).read_bytes()).hexdigest() == ORIGINAL, "review original release")


def running():
    return b"state = running" in ctl("print", TARGET, required=False)


def rollback():
    verify_config()
    prev = (HERE / "previous.plist").read_bytes()
    verify(PLIST.read_bytes() in (prev, (HERE / "next.plist").read_bytes()), "different release active")
    if not running() or PLIST.read_bytes() != prev:
        switch(prev, HERE)
    verify(running(), "restore failed")
    print("restored Mac rust-v2")


def activate(binary):
    verify_config()
    plist = plistlib.loads(PLIST.read_bytes())
    verify(
        plist["ProgramArguments"] == [str(OLD / NAME), str(OLD / "settings.json")] and running(),
        "unexpected service",
    )
    subprocess.run(["/usr/bin/codesign", "--verify", str(binary)], check=True)
    HERE.mkdir(mode=0o700)
    shutil.copyfile(binary, HERE / NAME)
    (HERE / NAME).chmod(0o700)
    shutil.copyfile(PLIST, HERE / "previous.plist")
    plist["ProgramArguments"][0] = str(HERE / NAME)
    (HERE / "next.plist").write_bytes(plistlib.dumps(plist))
    try:
        switch((HERE / "next.plist").read_bytes(), HERE)
        verify_config()
        verify(running(), "new service failed")
    except BaseException:
        rollback()
        raise
    print("Mac rust-v3 running with unchanged v2 settings")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["activate", "rollback"])
    parser.add_argument("--binary", type=Path)
    args = parser.parse_args()
    os.umask(0o077)
    if args.action == "rollback":
        rollback()
    elif args.binary:
        activate(args.binary.resolve(strict=True))
    else:
        parser.error("supply --binary")
