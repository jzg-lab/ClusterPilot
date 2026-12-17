"""Run signed Linux node archives on an empty rootfs. Docker and Python stay on the host."""
import argparse
from contextlib import ExitStack
import hashlib
import io
import json
from pathlib import Path
import secrets
import subprocess
import tarfile

from node_package import check, output, wait_for


PROGRAMS = {"cpilot", "clusterpilot-network", "easytier-core", "easytier-cli"}
CONTENTS = PROGRAMS | {"release.json", "GUIDE.txt", "NOTICE.txt"}
NODE = "/state/node/cpilot"


def docker(*args, data=None, failed=False):
    proc = subprocess.run(["docker", *args], capture_output=True, input=data, timeout=150)
    if (proc.returncode != 0) != failed:
        raise RuntimeError(f"docker {args[0]} failed: " + proc.stderr.decode(errors="replace")[:256])
    return proc.stdout.strip()


def rootfs(archives, checksums):
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w") as dest:
        for release, path, digest in zip(("first", "next"), archives, checksums):
            data = path.read_bytes()
            check(hashlib.sha256(data).hexdigest() == digest, "archive digest mismatch")
            seen = set()
            with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as src:
                for item in src:
                    if item.isdir() and item.name == "clusterpilot-node":
                        continue
                    name = item.name.split("/")[-1]
                    check(item.isfile() and item.name == f"clusterpilot-node/{name}"
                          and name in CONTENTS and name not in seen and item.size < (64 << 20),
                          "unexpected archive entry")
                    entry = tarfile.TarInfo(f"{release}/{name}")
                    entry.size = item.size
                    entry.mode = 0o700 if name in PROGRAMS else 0o600
                    dest.addfile(entry, src.extractfile(item))
                    seen.add(name)
            check(seen == CONTENTS, "incomplete archive")
    return buf.getvalue()


def verify(stack, args):
    label = "cp-clean-" + secrets.token_hex(8)
    image = "local/" + label + ":test"
    docker("import", "--platform", "linux/amd64", "-", image,
           data=rootfs(args.archive, args.sha256))
    stack.callback(docker, "image", "rm", image)
    docker("volume", "create", label)
    stack.callback(docker, "volume", "rm", label)
    common = ["--pull=never", "--platform", "linux/amd64", "--network", "none", "--read-only",
              "--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--tmpfs", "/tmp",
              "--mount", f"type=volume,src={label},dst=/state", image]

    def once(*cmd, failed=False):
        return docker("run", "--rm", *common, *cmd, failed=failed)

    def active(*cmd):
        return json.loads(docker("exec", label, NODE, *cmd))

    once("/first/cpilot", "install", "/state/node", "0"*64, failed=True)
    initial = json.loads(once("/first/cpilot", "install", "/state/node", args.pin))["release"]
    check(json.loads(once(NODE, "doctor"))["bundle_verified"], "first install invalid")
    head = json.loads(once(NODE, "create", label, "node1", "testsite", "10.213.54.1",
                           "127.0.0.1:20101", "/state/owner", "port=18800", "loopback"))["head"]
    output("verified scratch install", serial=initial, files_per_release=len(CONTENTS))
    docker("run", "-d", "--name", label, *common, NODE, "run")
    stack.callback(docker, "rm", "-f", label)

    def ready(serial):
        row = active("status")
        return (row["state"] == "ready_local" and row["release"] == serial
                and row["membership"]["head"]["digest"] == head)

    wait_for("initial startup", lambda: ready(initial))
    switched = active("upgrade", "/next")
    new = switched["release"]
    check(switched["switched"] and new > initial, "upgrade failed")
    wait_for("upgraded", lambda: ready(new))
    docker("restart", "-t", "30", label)
    wait_for("restarted", lambda: ready(new))
    check(active("doctor")["bundle_verified"], "upgrade not verified")
    check(active("rollback")["release"] == initial, "rollback failed")
    wait_for("rolled back", lambda: ready(initial))
    docker("stop", "-t", "30", label)
    check(docker("inspect", "--format", "{{.State.ExitCode}}", label) == b"0", "unclean shutdown")
    check(json.loads(once(NODE, "doctor"))["bundle_verified"], "rollback not verified")
    once(NODE, "uninstall", "keep-state")
    output("supervisor restart, rollback, clean shutdown and uninstall", upgrade=new, restored=initial)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", nargs=2, type=Path)
    parser.add_argument("pin")
    parser.add_argument("--sha256", nargs=2, required=True)
    with ExitStack() as cleanup:
        verify(cleanup, parser.parse_args())
    output("temporary image, container and state volume removed")
