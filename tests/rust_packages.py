"""Audit disposable release directories. Development tool, never installed."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import sys

# Every allowed filename is independent of the build scripts. A new product
# entry must specify its role, runtime and service here as well as in the package.
UI = "index.html style.css static/app.js static/scene.js".split()
LAYOUT = {
    "bootstrap": "clusterpilot-bootstrap-install clusterpilot-executor clusterpilot-executor.service "
                 "clusterpilot-node clusterpilot-prepare easytier-core",
    "admission/A": "clusterpilot-admission-guard clusterpilot-admission-maintenance clusterpilot-admission-monitor "
                   "clusterpilot-admission-monitor.service clusterpilot-admission-publisher.service.in "
                   "clusterpilot-links clusterpilot-membership",
    "admission/B": "clusterpilot-admission-maintenance clusterpilot-admission-source "
                   "clusterpilot-admission-source.service clusterpilot-links",
    "admission/links/linux": "clusterpilot-link-local.service clusterpilot-links clusterpilot-links.service "
                             "clusterpilot-peer-snapshot clusterpilot-peers.service clusterpilot-peers.timer",
    "admission/links/mac": "clusterpilot-links",
    "admission/links/web": "clusterpilot-web",
    "admission/links/standby/linux": "clusterpilot-standby",
    "admission/links/standby/mac": "clusterpilot-standby",
    "device/A": "clusterpilot clusterpilot-device clusterpilot-device-maintenance clusterpilot-device-publish "
                "device-renew.service.in device-renew.timer",
    "device/B": "clusterpilot clusterpilot-device clusterpilot-device-maintenance clusterpilot-node",
    "device/C": "clusterpilot-device clusterpilot-device-maintenance clusterpilot-node",
    "listener": "clusterpilot-listener-maintenance clusterpilot-node",
    "mac_publisher": "clusterpilot-membership clusterpilot-publisher easytier-core easytier-cli",
    "independent": "clusterpilot-admission-guard clusterpilot-membership independent-publisher.service.in",
    "publishers": "clusterpilot-provision clusterpilot-publication publication.service.in",
    "status": "clusterpilot-device-status read-status.service.in",
    "globe": "clusterpilot-receipts clusterpilot-web-maintenance exit-catalog.json",
    "relay": "clusterpilot-relay-maintenance easytier-cli easytier-core",
    "project": "CONTENTS.txt clusterpilot-project-maintenance",
    "project/A": "bin/clusterpilot bin/clusterpilot-ui pi/clusterpilot.ts systemd/clusterpilot-controller.service "
                 "systemd/clusterpilot-ui.service",
    "project/web": "clusterpilot-web systemd/clusterpilot-web.service",
}

# Runtime contract independent from the files copied by the bundle builders.
# A matching basename alone could point at an older installation.
SERVICES = {
    "clusterpilot-executor": ("cp-executor", "cp-executor",
        "/opt/clusterpilot/bin/clusterpilot-executor executor /etc/clusterpilot/executor/settings.json"),
    "clusterpilot-controller": ("cp-controller", "cp-controller",
        "/opt/clusterpilot/bin/clusterpilot controller /etc/clusterpilot/controller/settings.json"),
    "clusterpilot-ui": ("cp-agent", "cp-agent", "/opt/clusterpilot/bin/clusterpilot-ui"),
    "clusterpilot-web": (None, None, "/opt/clusterpilot-web/clusterpilot-web serve"),
    "clusterpilot-admission-monitor": ("root", None,
        "/opt/clusterpilot-admission/clusterpilot-admission-monitor"),
    "clusterpilot-admission-source": ("root", None,
        "/opt/clusterpilot-admission/clusterpilot-admission-source serve"),
    "clusterpilot-admission-publisher": ("cp-admission", None,
        "/opt/clusterpilot-admission/clusterpilot-admission-guard %d/publisher.json "
        "/var/lib/clusterpilot-admission-publisher/contact /run/clusterpilot-admission-publisher --provisioned"),
    "independent-publisher": ("cp-admission-f", None,
        "/opt/clusterpilot-admission-f/clusterpilot-admission-guard %d/publisher.json "
        "/var/lib/clusterpilot-admission-f/contact /run/clusterpilot-admission-f --provisioned --contact F"),
    "clusterpilot-links": ("clusterpilot-links", None,
        "/opt/clusterpilot-links/clusterpilot-links serve /opt/clusterpilot-links/easytier-cli"),
    "clusterpilot-link-local": ("root", None,
        "/opt/clusterpilot-links/clusterpilot-links local /opt/clusterpilot-links/easytier-cli"),
    "clusterpilot-peers": (None, "cp-agent", "/opt/clusterpilot-links/clusterpilot-peer-snapshot"),
    "device-renew": ("cp-device-signer", "cp-device-signer", "@BASE@/clusterpilot-device-publish"),
    "read-status": ("cp-controller", "cp-controller", "@BASE@/clusterpilot-device-status"),
    "publication": ("root", None, "@BASE@/clusterpilot-publication"),
}
DYNAMIC_USERS = {"clusterpilot-web", "clusterpilot-links", "clusterpilot-admission-publisher",
                 "independent-publisher"}
TIMERS = {"clusterpilot-peers": ("1s", "5s", "1s"), "device-renew": ("25s", "60s", "3s")}


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def entries(root):
    files = set()
    dirs = set()
    for entry in root.rglob("*"):
        check(not entry.is_symlink(), f"symlink in candidate: {entry}")
        if entry.is_dir():
            dirs.add(entry)
        else:
            check(entry.is_file() and entry.stat().st_nlink == 1, f"not an independent file: {entry}")
            files.add(entry)
    return dirs, files


def manifest(directory, expected):
    records = set()
    for line in (directory/"SHA256SUMS").read_text().splitlines():
        digest, delim, name = line.partition("  ")
        path = directory/name
        check(delim and name in (str(Path(name)), "./"+str(Path(name)))
              and path in expected and path not in records, f"invalid manifest entry {name}")
        check(digest == hashlib.sha256(path.read_bytes()).hexdigest(), f"digest mismatch {path}")
        records.add(path)
    check(records == expected, f"unlisted payload: {expected-records}")


def directives(path, section):
    # These are deliberately simple generated units. Do not silently interpret
    # later resets, duplicate directives or multi-line command overrides.
    pairs = {}
    active = False
    for line in path.read_text().splitlines():
        line = line.strip()
        if not line or line.startswith(("#", ";")):
            continue
        if line.startswith("["):
            active = line == "["+section+"]"
        elif active:
            name, sep, value = line.partition("=")
            check(sep and not line.endswith("\\"), f"invalid {section} line in {path}")
            pairs.setdefault(name.strip(), []).append(value.strip())
    return pairs


def verify_service(path, binaries):
    name = path.name.split(".service")[0]
    user, group, cmd = SERVICES[name]
    fields = directives(path, "Service")
    execution = {k: v for k, v in fields.items() if k.startswith("Exec")}
    check(execution == {"ExecStart": [cmd]}, f"unexpected command in {path}")
    check(fields.get("User", []) == ([user] if user else [])
          and fields.get("Group", []) == ([group] if group else [])
          and fields.get("DynamicUser", []) == (["yes"] if name in DYNAMIC_USERS else []),
          f"unexpected service identity in {path}")
    base = path.parent
    if base.name == "systemd":
        base = base.parent
        if base.name == "A":
            base /= "bin"
    check(base/Path(cmd.split()[0]).name in binaries, f"unpackaged service entry {path}")


def verify_timer(path, services):
    start, interval, accuracy = TIMERS[path.stem]
    fields = directives(path, "Timer")
    check(fields == {"OnBootSec": [start], "OnUnitInactiveSec": [interval], "AccuracySec": [accuracy]},
          f"unexpected timer target or schedule in {path}")
    check(sum(path.with_suffix(suffix) in services for suffix in (".service", ".service.in")) == 1,
          f"no unique service for {path}")


def verify(root):
    expected = {root/base/f for base, names in LAYOUT.items() for f in [*names.split(), "SHA256SUMS"]}
    for base in ("globe/public", "project/A/ui", "project/web/public"):
        expected.update(root/base/name for name in UI)
    dirs, files = entries(root)
    check(files == expected, f"unexpected or missing payload: {files ^ expected}")
    parents = {parent for f in expected for parent in f.parents if root in parent.parents}
    check(dirs == parents, "unexpected directory in candidate")
    for base in LAYOUT:
        directory = root/base
        manifest(directory, {f for f in files if directory in f.parents and f != directory/"SHA256SUMS"})
    binaries, services, timers = set(), set(), set()
    for file in files:
        if file.suffix == "" and file.name != "SHA256SUMS":
            check(file.stat().st_mode & 0o111, f"not executable {file}")
            mac = bool({"mac", "mac_publisher"} & set(file.relative_to(root).parts))
            desc = subprocess.check_output(["file", "-b", file], text=True)
            expected_format = ("Mach-O", "arm64") if mac else ("ELF", "x86-64", "statically linked")
            check(all(part in desc for part in expected_format), f"wrong target {file}: {desc}")
            if mac and sys.platform == "darwin":
                lines = subprocess.check_output(["otool", "-L", file], text=True).splitlines()[1:]
                check(lines and all(line.lstrip().startswith(("/System/Library/", "/usr/lib/"))
                                    for line in lines), f"unexpected runtime library for {file}")
            binaries.add(file)
        if file.name.endswith((".service.in", ".service")):
            services.add(file)
        if file.suffix == ".timer":
            timers.add(file)
    check({s.name.split(".service")[0] for s in services} == SERVICES.keys(), "service list differs")
    check({t.stem for t in timers} == TIMERS.keys(), "timer list differs")
    for service in services:
        verify_service(service, binaries)
    for timer in timers:
        verify_timer(timer, services)
    print(f"Verified {len(files)} files, {len(LAYOUT)} manifests, {len(binaries)} executables, "
          f"{len(services)} service definitions, {len(timers)} timers")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    verify(parser.parse_args().directory.resolve(strict=True))
