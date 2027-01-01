"""A-only network API upgrade over the verified web4 deployment.

Use prepare with exactly the four registered report verification keys on stdin.
The web11 globe update supplies only the four existing web assets and
release checks. It reuses the verified gateway binary, service and catalog.
The owner cognition release also installs a gateway and a stdio graph reader.
Its reviewed projection stays in a versioned private state directory.
"""
import argparse
import base64
import fcntl
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time

RELEASES = Path("/opt/clusterpilot-releases")
PREVIOUS = RELEASES / "20261213-web4"
STAGE = RELEASES / "20261213-links1"
CURRENT = Path("/opt/clusterpilot-web")
WEB = RELEASES / "20261213-web5"
POLICY = Path("/var/lib/clusterpilot-web/links-policy.json")
KEYS = Path("/etc/clusterpilot/links-registry.json")
SERVICE = "clusterpilot-web.service"
TIMER = "clusterpilot-protect-links1"
UPGRADE = Path(__file__).resolve().parent == RELEASES / "20261213-links2"
if UPGRADE:
    PREVIOUS, STAGE, WEB = WEB, RELEASES / "20261213-links2", RELEASES / "20261213-web6"
    TIMER = "clusterpilot-protect-links2"
if Path(__file__).resolve().parent == RELEASES / "20261213-links3":
    UPGRADE = True
    PREVIOUS, STAGE, WEB = RELEASES / "20261213-web6", RELEASES / "20261213-links3", RELEASES / "20261213-web7"
    TIMER = "clusterpilot-protect-links3"
if Path(__file__).resolve().parent == RELEASES / "20261213-links4":
    UPGRADE = True
    PREVIOUS, STAGE, WEB = RELEASES / "20261213-web7", RELEASES / "20261213-links4", RELEASES / "20261213-web8"
    TIMER = "clusterpilot-protect-links4"
DELIVERY = Path(__file__).resolve().parent == RELEASES / "20261213-r9"
if DELIVERY:
    UPGRADE = True
    PREVIOUS, STAGE, WEB = RELEASES / "20261213-web8", RELEASES / "20261213-r9", RELEASES / "20261213-web9"
    TIMER = "clusterpilot-protect-web9"
PUBLICATION = Path(__file__).resolve().parent == RELEASES / "20261214-r10"
if PUBLICATION:
    UPGRADE = True
    PREVIOUS, STAGE, WEB = RELEASES / "20261213-web9", RELEASES / "20261214-r10", RELEASES / "20261214-web10"
    TIMER = "clusterpilot-protect-web10"
REVIEW = Path(__file__).resolve().parent == RELEASES / "20261214-r11"
if REVIEW:
    UPGRADE = True
    PREVIOUS, STAGE, WEB = RELEASES / "20261214-web10", RELEASES / "20261214-r11", RELEASES / "20261214-web11"
    TIMER = "clusterpilot-protect-web11"
GLOBE = Path(__file__).resolve().parent == RELEASES / "20261214-r11-globe1"
if GLOBE:
    UPGRADE = True
    PREVIOUS = RELEASES / "20261214-web11"
    STAGE = RELEASES / "20261214-r11-globe1"
    WEB = RELEASES / "20261214-web11-globe1"
    TIMER = "clusterpilot-protect-web11-globe1"
COGNITION = Path(__file__).resolve().parent == RELEASES / "20261222-r13-cognition1"
if COGNITION:
    UPGRADE = GLOBE = True
    PREVIOUS = RELEASES / "20261214-web11-globe1"
    STAGE = RELEASES / "20261222-r13-cognition1"
    WEB = RELEASES / "20261222-web13-cognition1"
    TIMER = "clusterpilot-protect-web13-cognition1"
    GRAPH = POLICY.parent / "cognition-20261222-v1"
DEVICES = Path(__file__).resolve().parent == RELEASES / "20261222-r15-apricot"
if DEVICES:
    UPGRADE = GLOBE = COGNITION = True
    PREVIOUS = RELEASES / "20261222-web13-cognition1"
    STAGE = RELEASES / "20261222-r15-apricot"
    WEB = RELEASES / "20261222-web15-apricot"
    TIMER = "clusterpilot-protect-web15-apricot"
    GRAPH = POLICY.parent / "cognition-20261222-v3"
ORBIT = Path(__file__).resolve().parent == RELEASES / "20261222-r16-mist"
if ORBIT:
    UPGRADE = GLOBE = COGNITION = True
    PREVIOUS = RELEASES / "20261222-web15-apricot"
    STAGE = RELEASES / "20261222-r16-mist"
    WEB = RELEASES / "20261222-web16-mist"
    TIMER = "clusterpilot-protect-web16-mist"
    GRAPH = POLICY.parent / "cognition-20261222-v3"
SPACE_BUILDS = {
    "20261223-r17-spaces": "20261223-web17-spaces",
    "20261223-r18-spaces2": "20261223-web18-spaces2",
    "20261223-r19-spaces3": "20261223-web19-spaces3",
    "20261223-r20-services": "20261223-web20-services",
    "20261223-r21-inventory": "20261223-web21-inventory",
    "20261224-r22-groups": "20261224-web22-groups",
    "20261224-r23-groups2": "20261224-web23-groups2",
    "20261224-r24-navigation": "20261224-web24-navigation",
    "20261224-r25-preview": "20261224-web25-preview",
    "20261224-r26-catalog": "20261224-web26-catalog",
    "20261226-r27-paths": "20261226-web27-paths",
    "20270101-r29-profiles": "20270101-web29-profiles",
    "20261229-r28-admin": "20261229-web28-admin",
}
HERE = Path(__file__).resolve().parent
SPACES = HERE.parent == RELEASES and HERE.name in SPACE_BUILDS
SPACES2 = HERE == RELEASES / "20261223-r18-spaces2"
GROUP_RETRY = HERE == RELEASES / "20261224-r23-groups2"
REPORT_WAIT = HERE == RELEASES / "20261223-r19-spaces3" or GROUP_RETRY
SERVICES = HERE == RELEASES / "20261223-r20-services"
INVENTORY = HERE == RELEASES / "20261223-r21-inventory"
PREVIEW = HERE == RELEASES / "20261224-r25-preview"
SPLIT = HERE == RELEASES / "20261224-r26-catalog"
PATHS = HERE == RELEASES / "20261226-r27-paths"
ADMIN = HERE == RELEASES / "20261229-r28-admin"
PROFILES = HERE == RELEASES / "20270101-r29-profiles"
CURRENT_CATALOG = PATHS or ADMIN or PROFILES
UI = "clusterpilot-ui.service"
ADMIN_CONF = Path("/etc/systemd/system/clusterpilot-ui.service.d/95-clusterpilot-web28.conf")
NAVIGATION = HERE == RELEASES / "20261224-r24-navigation" or PREVIEW or SPLIT or CURRENT_CATALOG
ORGANIZED = HERE == RELEASES / "20261224-r22-groups" or GROUP_RETRY or NAVIGATION
if SPACES:
    UPGRADE = GLOBE = COGNITION = True
    PREVIOUS = RELEASES / ("20261223-web19-spaces3" if SERVICES else "20261222-web16-mist")
    if INVENTORY:
        PREVIOUS = RELEASES / "20261223-web20-services"
    if ORGANIZED:
        PREVIOUS = RELEASES / ("20261224-web22-groups" if NAVIGATION else "20261223-web21-inventory")
    if PREVIEW or SPLIT:
        PREVIOUS = RELEASES / "20261224-web24-navigation"
    if PATHS:
        PREVIOUS = RELEASES / "20261224-web26-catalog"
    if ADMIN:
        PREVIOUS = RELEASES / "20261226-web27-paths"
    if PROFILES:
        PREVIOUS = RELEASES / "20261229-web28-admin"
    STAGE = HERE
    WEB = RELEASES / SPACE_BUILDS[HERE.name]
    TIMER = "clusterpilot-protect-" + WEB.name.split("-", 1)[1]
    GRAPH = POLICY.parent / "cognition-20261223-v4"
PAGE_TIMER = TIMER + "-page"
CATALOG = Path("/etc/clusterpilot/exit/catalog.json")
PROJECTION = Path("/etc/systemd/system/clusterpilot-publication.service")
PUBLISHERS = POLICY.with_name("publishers.json")
FEED = Path("/run/clusterpilot-publication/approved.signed")
STATUS = Path("/etc/systemd/system/clusterpilot-read-status.service")
SUMMARY = Path("/run/clusterpilot-read-status/status.json")


def check(cond, reason):
    if not cond:
        raise RuntimeError(reason)


def run(*args, cwd=STAGE):
    subprocess.run(args, capture_output=True, cwd=cwd, timeout=45, check=True)


def switch(path):
    tmp = CURRENT.with_suffix(".links1")
    tmp.symlink_to(path)
    tmp.replace(CURRENT)
    run("systemctl", "restart", SERVICE)
    run("systemctl", "is-active", SERVICE)


def idle_chat():
    db = sqlite3.connect("file:/var/lib/clusterpilot-agent/web-chat.sqlite3?mode=ro", uri=True)
    try:
        check(not db.execute("SELECT 1 FROM turns WHERE state='working' LIMIT 1").fetchone(),
              "wait for the current conversation")
    finally:
        db.close()


def admin_ui(install):
    # Only this UI process sees the new files. The signed-off r4 tree remains intact.
    content = (STAGE / "web-admin.conf").read_bytes()
    if install:
        with ADMIN_CONF.open("xb") as f:
            f.write(content)
    elif os.path.lexists(ADMIN_CONF):
        check(not ADMIN_CONF.is_symlink() and ADMIN_CONF.read_bytes() == content, "UI override changed")
        ADMIN_CONF.unlink()
    else:
        return
    run("systemctl", "daemon-reload")
    run("systemctl", "restart", UI)
    run("systemctl", "is-active", UI)


def check_admin_ui():
    check(not ADMIN_CONF.is_symlink() and ADMIN_CONF.read_bytes() == (STAGE / "web-admin.conf").read_bytes(),
          "unexpected UI override")
    run("systemctl", "is-active", UI)
    pid = subprocess.check_output(["systemctl", "show", "-p", "MainPID", "--value", UI], text=True).strip()
    root = Path("/proc") / pid / "root"
    for line in ADMIN_CONF.read_text().splitlines():
        if line.startswith("BindReadOnlyPaths="):
            source, target = line.split("=", 1)[1].split(":")
            run("cmp", source, root / target.lstrip("/"))


def status_unit():
    base = RELEASES / "20261213-r9" if PUBLICATION or REVIEW or GLOBE else STAGE
    return (base / "read-status.service.in").read_bytes().replace(b"@BASE@", os.fsencode(base))


def check_status():
    check(not STATUS.is_symlink() and STATUS.read_bytes() == status_unit(), "status service changed")
    for action in ("is-enabled", "is-active"):
        run("systemctl", action, STATUS.name)
    for _ in range(12):
        try:
            data = json.loads(SUMMARY.read_bytes())
            if -1000 <= time.time() * 1000 - data["observedAtMs"] < 40000:
                return
        except FileNotFoundError:
            pass
        time.sleep(1)
    raise RuntimeError("read delivery summary unavailable")


def install_status():
    with STATUS.open("xb") as out:
        out.write(status_unit())
        out.flush()
        os.fchmod(out.fileno(), 0o644)
        os.fsync(out.fileno())
    run("systemctl", "daemon-reload")
    run("systemctl", "enable", "--now", STATUS.name)
    check_status()


def remove_status():
    if os.path.lexists(STATUS):
        check(not STATUS.is_symlink() and STATUS.read_bytes() == status_unit(), "unrelated unit")
        run("systemctl", "disable", "--now", STATUS.name)
        STATUS.unlink()
        run("systemctl", "daemon-reload")


def projection_unit():
    base = RELEASES / "20261214-r10" if REVIEW or GLOBE else STAGE
    return (base / "publication.service.in").read_bytes().replace(b"@BASE@", os.fsencode(base))


def check_projection(require_feed):
    check(not PROJECTION.is_symlink() and PROJECTION.read_bytes() == projection_unit(), "unexpected unit")
    check(PUBLISHERS.is_file() and not PUBLISHERS.is_symlink() and PUBLISHERS.stat().st_mode & 0o777 == 0o600
          and PUBLISHERS.stat().st_uid == POLICY.stat().st_uid, "publisher registry changed")
    for action in ("is-enabled", "is-active"):
        run("systemctl", action, PROJECTION.name)
    if require_feed:
        for _ in range(15):
            try:
                if (FEED.is_file() and not FEED.is_symlink() and FEED.stat().st_gid == POLICY.stat().st_gid
                        and FEED.stat().st_mode & 0o777 == 0o640 and FEED.stat().st_uid == 0
                        and FEED.read_bytes() == Path("/var/lib/clusterpilot-admission-monitor/current.signed").read_bytes()):
                    return
            except FileNotFoundError:
                pass
            time.sleep(1)
        raise RuntimeError("no verified projection")


def prepare_publishers():
    run("python3", "-IB", "link_gateway.py", "verify", cwd=RELEASES / "20261213-r9")
    check(not any(os.path.lexists(path) for path in (PROJECTION, FEED.parent, PUBLISHERS)), "existing publishers")
    info = POLICY.stat()
    check(info.st_uid != 0 and info.st_uid == info.st_gid, "unexpected web identity")
    with PUBLISHERS.open("xb") as out:
        os.fchmod(out.fileno(), 0o600)
        os.fchown(out.fileno(), info.st_uid, info.st_gid)
        out.write(b'{"revision":1,"entries":[],"changes":[]}')
        out.flush()
        os.fsync(out.fileno())


def install_projection():
    with PROJECTION.open("xb") as out:
        out.write(projection_unit())
        out.flush()
        os.fchmod(out.fileno(), 0o644)
        os.fsync(out.fileno())
    run("systemctl", "daemon-reload")
    run("systemctl", "enable", "--now", PROJECTION.name)
    check_projection(True)


def remove_projection():
    # An upgrade rollback must never replace a roster or lose a tombstone.
    if os.path.lexists(PROJECTION):
        check(not PROJECTION.is_symlink() and PROJECTION.read_bytes() == projection_unit(), "unrelated projection")
        run("systemctl", "disable", "--now", PROJECTION.name)
        PROJECTION.unlink()
        run("systemctl", "daemon-reload")


def catalogs():
    current = (STAGE / "exit-catalog.json").read_bytes()
    v = json.loads(current)
    project = dict(id="ClusterPilot", kind="project", owner="Mac", revision="", allowed=[])
    check(v["generation"] == 2 and len(v["items"]) == 7 and v["items"][-1] == project,
          "unexpected project inventory")
    v["items"].pop()
    v["generation"] = 1
    original = (json.dumps(v, separators=(",", ":")) + "\n").encode()
    return original, current


def live_catalog():
    folder = CATALOG.parent
    check(folder.resolve(strict=True) == folder and folder.stat().st_uid == 0
          and not folder.stat().st_mode & 0o022, "check inventory directory")
    check(CATALOG.is_file() and not CATALOG.is_symlink() and CATALOG.stat().st_uid == 0
          and CATALOG.stat().st_nlink == 1 and CATALOG.stat().st_mode & 0o777 == 0o644,
          "check inventory ownership")
    return CATALOG.read_bytes()


def change_catalog(reverse=False):
    original, current = catalogs()
    source, destination = (current, original) if reverse else (original, current)
    if reverse and live_catalog() == destination:
        return
    check(live_catalog() == source and list(CATALOG.parent.iterdir()) == [CATALOG],
          "inventory changed or independent reports need review")
    with tempfile.NamedTemporaryFile(dir=CATALOG.parent, delete=False) as pending:
        try:
            os.fchmod(pending.fileno(), 0o644)
            pending.write(destination)
            pending.flush()
            os.fsync(pending.fileno())
            check(live_catalog() == source, "inventory changed")
            os.replace(pending.name, CATALOG)
            fd = os.open(CATALOG.parent, os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(fd)
            finally:
                os.close(fd)
        finally:
            Path(pending.name).unlink(missing_ok=True)
    check(live_catalog() == destination, "inventory migration failed")


def check_inventory_upgrade():
    # The original workspace is always retained for rollback.
    if GROUP_RETRY:
        original = RELEASES / "20261224-r22-groups"
        run("sha256sum", "--strict", "-c", "SHA256SUMS", cwd=original)
        for name in ("clusterpilot-services", "public/static/cognition.js", "public/static/cognition.css"):
            run("cmp", STAGE / name, original / name)
    previous = PREVIOUS / "enrollment.json"
    check(previous.is_file() and not previous.is_symlink() and previous.stat().st_nlink == 1
          and previous.stat().st_uid == 0 and not previous.stat().st_mode & 0o022, "unexpected enrollment")
    schedule = POLICY.parent / ("inventory-26" if CURRENT_CATALOG else "inventory-21") / "schedule.json"
    check(schedule.is_file() and not schedule.is_symlink() and schedule.stat().st_nlink == 1
          and schedule.stat().st_uid == POLICY.stat().st_uid and not schedule.stat().st_mode & 0o077,
          "unexpected schedule")
    unchanged = ("clusterpilot-cognition", "public/index.html", "public/style.css",
                 "public/static/app.js", "public/cognition.html")
    if not NAVIGATION:
        unchanged += ("clusterpilot-web", "public/static/scene.js")
    if PREVIEW:
        unchanged += ("clusterpilot-web", "clusterpilot-services", "public/static/terrain.bin",
                      "public/static/cognition.css")
    if SPLIT:
        unchanged = ("public/index.html", "public/style.css", "public/static/app.js", "public/static/terrain.bin")
    if CURRENT_CATALOG:
        ready = PREVIOUS / "inventory.ready"
        check(ready.is_file() and not ready.is_symlink() and ready.stat().st_uid == 0
              and ready.stat().st_nlink == 1 and ready.stat().st_size == 0, "previous catalog not confirmed")
        unchanged = ("clusterpilot-web", "clusterpilot-cognition", "clusterpilot-services",
                     "public/index.html", "public/style.css", "public/static/app.js",
                     "public/static/terrain.bin", "public/static/scene.js")
        if PROFILES:
            unchanged = unchanged[1:]  # Only the gateway and cognition assets change.
        if ADMIN:
            unchanged = ("public/static/terrain.bin",)
    for name in unchanged:
        run("cmp", STAGE / name, PREVIOUS / name)
    run("cmp", STAGE / "project.json", GRAPH / "project.json")
    for name in ("members.json", "inventory_release.py"):
        run("cmp", STAGE / name, RELEASES / "20261223-r21-inventory" / name)


def check_gateway_access():
    # Root can verify a site whose public directories the DynamicUser cannot enter.
    identity = POLICY.stat()
    check(identity.st_uid == identity.st_gid != 0, "unexpected web identity")
    subprocess.run(["sha256sum", "--strict", "--quiet", "-c", WEB / "SHA256SUMS"],
                   cwd=WEB, user=identity.st_uid, group=identity.st_gid, extra_groups=[],
                   capture_output=True, timeout=45, check=True)


def prepare():
    if GLOBE:
        prior_tool = "20261214-r11-globe1" if COGNITION else "20261214-r11"
        if DEVICES:
            prior_tool = "20261222-r13-cognition1"
        if ORBIT:
            prior_tool = "20261222-r15-apricot"
        if SPACES:
            prior_tool = "20261223-r19-spaces3" if SERVICES else "20261222-r16-mist"
        if INVENTORY:
            prior_tool = "20261223-r20-services"
        if ORGANIZED:
            prior_tool = "20261224-r22-groups" if NAVIGATION else "20261223-r21-inventory"
        if PREVIEW or SPLIT:
            prior_tool = "20261224-r24-navigation"
        if PATHS:
            prior_tool = "20261224-r26-catalog"
        if ADMIN:
            prior_tool = "20261226-r27-paths"
        if PROFILES:
            prior_tool = "20261229-r28-admin"
        run("python3", "-IB", "link_gateway.py", "verify", cwd=RELEASES / prior_tool)
        check(live_catalog() == catalogs()[1], "inventory changed")
        check_projection(True)
        check_status()
        assets = STAGE / "public"
        expected = {"index.html", "style.css", "static", "static/app.js", "static/scene.js"}
        if COGNITION:
            expected.update({"cognition.html", "static/cognition.css", "static/cognition.js"})
            if NAVIGATION:
                expected.add("static/terrain.bin")
            if ORGANIZED:
                check_inventory_upgrade()
            elif INVENTORY:
                run("sha256sum", "--strict", "-c", "SHA256SUMS", cwd=PREVIOUS)
                run("cmp", STAGE / "project.json", GRAPH / "project.json")
                check(not os.path.lexists(POLICY.parent / "inventory-21"), "review private inventory")
            elif SERVICES:
                # Rebuild the read-only kernel. Retain the existing gateway,
                # v4 snapshot, management page and all device permissions.
                run("sha256sum", "--strict", "-c", "SHA256SUMS", cwd=PREVIOUS)
                run("cmp", STAGE / "project.json", GRAPH / "project.json")
                run("cmp", STAGE / "clusterpilot-web", PREVIOUS / "clusterpilot-web")
                for rel in ("index.html", "style.css", "static/app.js", "static/scene.js"):
                    run("cmp", assets / rel, PREVIOUS / "public" / rel)
            elif ORBIT or SPACES2 or REPORT_WAIT:
                # Both spaces retries start from web16. Reuse the staged v4.
                # For the longer report window, the entire site must match web18.
                baseline = RELEASES / "20261223-web17-spaces" if SPACES2 else PREVIOUS
                if REPORT_WAIT:
                    baseline = RELEASES / "20261223-web18-spaces2"
                run("sha256sum", "--strict", "-c", "SHA256SUMS", cwd=baseline)
                run("cmp", STAGE / "project.json", GRAPH / "project.json")
                for name in ("clusterpilot-web", "clusterpilot-cognition"):
                    run("cmp", STAGE / name, baseline / name)
                unchanged = expected - {"static"}
                if not REPORT_WAIT:
                    unchanged.remove("static/cognition.js")
                for rel in unchanged:
                    run("cmp", assets / rel, baseline / "public" / rel)
            else:
                check(not os.path.lexists(GRAPH), "project projection exists")
        check(not assets.is_symlink() and {str(p.relative_to(assets)) for p in assets.rglob("*")} == expected,
              "unexpected web assets")
        for rel in expected:
            path = assets / rel
            check(not path.is_symlink() and (path.is_dir() if rel == "static" else path.is_file()),
                  "invalid web asset")
    if REVIEW:
        check(live_catalog() == catalogs()[0], "existing inventory changed")
        check_projection(True)
        check_status()
    if DELIVERY:
        check(not os.path.lexists(STATUS) and not os.path.lexists(SUMMARY.parent), "existing projection")
        run("python3", "-B", "device_release.py", "A", "verify", cwd=RELEASES / "20261213-r7")
    registry = json.loads(KEYS.read_bytes() if UPGRADE else sys.stdin.buffer.read(1025))
    check(set(registry) == {"A", "B", "C", "Mac"} and len(set(registry.values())) == 4,
          "expected distinct registered devices")
    for text in registry.values():
        check(len(base64.b64decode(text, validate=True)) == 32, "bad device registration")
    for file in ((WEB,) if UPGRADE else (WEB, POLICY, KEYS)):
        check(not os.path.lexists(file), "existing setup needs review")
    if UPGRADE:
        check(POLICY.is_file() and not POLICY.is_symlink() and POLICY.stat().st_mode & 0o077 == 0,
              "existing policy required")
    run("sha256sum", "--strict", "-c", "SHA256SUMS", cwd=PREVIOUS)
    run("cmp", PREVIOUS / SERVICE, Path("/etc/systemd/system") / SERVICE)
    WEB.mkdir(mode=0o755)
    shutil.copytree((STAGE if GLOBE else PREVIOUS) / "public", WEB / "public")
    shutil.copy(PREVIOUS / SERVICE, WEB)
    shutil.copy((PREVIOUS if GLOBE and not COGNITION else STAGE) / "clusterpilot-web", WEB)
    files = ["clusterpilot-web", SERVICE] + sorted(str(v.relative_to(WEB))
                                                   for v in (WEB / "public").rglob("*") if v.is_file())
    if COGNITION:
        shutil.copy(STAGE / "clusterpilot-cognition", WEB)
        files.append("clusterpilot-cognition")
    if INVENTORY or ORGANIZED:
        shutil.copy(STAGE / "clusterpilot-services", WEB)
        files.extend(["clusterpilot-services", "enrollment.json"])
    if ORGANIZED:
        shutil.copy(PREVIOUS / "enrollment.json", WEB)
        if CURRENT_CATALOG:
            (WEB / "inventory.ready").touch(mode=0o644, exist_ok=False)
            files.append("inventory.ready")
    elif INVENTORY:
        # The private administrative input is never in a release, shell
        # argument, browser API or log. Only non-secret verifiers reach WEB.
        sys.path.insert(0, str(STAGE))
        from inventory_release import seed
        seed(STAGE, WEB, GRAPH, POLICY, sys.stdin.buffer)
    if COGNITION and not (ORBIT or SPACES2 or REPORT_WAIT or SERVICES or INVENTORY or ORGANIZED):
        identity = POLICY.stat()
        check(identity.st_uid != 0 and identity.st_uid == identity.st_gid, "unexpected web identity")
        GRAPH.mkdir(mode=0o700)
        with (GRAPH / "project.json").open("xb") as out:
            out.write((STAGE / "project.json").read_bytes())
            out.flush()
            os.fchmod(out.fileno(), 0o400)
            os.fchown(out.fileno(), identity.st_uid, identity.st_gid)
            os.fsync(out.fileno())
        os.chown(GRAPH, identity.st_uid, identity.st_gid)
    with (WEB / "SHA256SUMS").open("xb") as f:
        subprocess.run(["sha256sum", *files], cwd=WEB, stdout=f, check=True)
    if PUBLICATION:
        prepare_publishers()
    if UPGRADE:
        return
    # This release touches neither the owner database nor its credentials.
    info = (POLICY.parent / "owner.json").stat()
    initial = [dict(policy=dict(revision=1, primary="B", standby="D"),
                    changedAtMs=int(time.time() * 1000), browserId="setup")]
    for file, data, mode in ((KEYS, dict(sorted(registry.items())), 0o644), (POLICY, initial, 0o600)):
        with file.open("xb") as out:
            os.fchmod(out.fileno(), mode)
            if file == POLICY:
                os.fchown(out.fileno(), info.st_uid, info.st_gid)
            out.write(json.dumps(data, separators=(",", ":")).encode())
            out.flush()
            os.fsync(out.fileno())


def protect():
    # Both deadlines start before the switch. No clock restarts on acceptance.
    # Only the two explicitly authorized retries have separate report windows.
    guards = [(TIMER, "35m"), (PAGE_TIMER, "12m")] if REPORT_WAIT else [(TIMER, "12m")]
    for unit, delay in guards:
        run("systemd-run", "--quiet", "--collect", "--on-active=" + delay, "--timer-property=AccuracySec=1s",
            "--unit=" + unit, "/usr/bin/python3", "-B", str(STAGE / "link_gateway.py"), "rollback")
        run("systemctl", "is-active", unit + ".timer")


def await_reports():
    check(REPORT_WAIT, "this release has no separate report window")
    # Operator has checked the owner page and permissions. Keep the
    # independent total deadline armed while waiting for signed reports.
    main("verify")
    run("systemctl", "is-active", TIMER + ".timer")
    run("systemctl", "is-active", PAGE_TIMER + ".timer")
    run("systemctl", "stop", PAGE_TIMER + ".timer")
    run("systemctl", "is-active", TIMER + ".timer")


def unprotect():
    if REPORT_WAIT:
        state = subprocess.check_output(["systemctl", "show", "-p", "ActiveState", "--value",
                                         PAGE_TIMER + ".timer"], text=True).strip()
        check(state == "inactive", "check owner page and permissions before waiting for reports")
    run("systemctl", "is-active", TIMER + ".timer")
    run("systemctl", "stop", TIMER + ".timer")


def split_inventory(install):
    sys.path.insert(0, str(STAGE))
    import migrate_service_inventory as migration
    migration.SCHEMA = STAGE / "records.sql"
    migration.stage_release(PREVIOUS, WEB, GRAPH, POLICY, install)


def main(action):
    check(os.geteuid() == 0 and Path(__file__).resolve().parent == STAGE
          and STAGE.stat().st_uid == 0 and not STAGE.stat().st_mode & 0o022, "wrong stage")
    check(CURRENT.is_symlink(), "check deployment")
    ready = WEB / "inventory.ready"
    if action == "rehearse":
        check(SPLIT, "not a catalog upgrade")
    if action == "await-reports":
        return await_reports()
    if action == "rollback":
        check(CURRENT.resolve() in (PREVIOUS, WEB), "unrelated release")
        if SPLIT:
            check(not os.path.lexists(ready), "reconcile post-confirmation inventory first")
        if REVIEW:
            run("sha256sum", "--strict", "-c", "SHA256SUMS", cwd=STAGE)
            change_catalog(reverse=True)
        if CURRENT.resolve() == WEB:
            run("sha256sum", "--strict", "-c", "SHA256SUMS", cwd=PREVIOUS)
            switch(PREVIOUS)
        elif SPLIT or ADMIN:
            # Conversion might have stopped the old gateway before switching.
            run("systemctl", "start", SERVICE)
        if ADMIN:
            admin_ui(False)
        if PUBLICATION:
            remove_projection()
        if DELIVERY:
            remove_status()
        return
    run("sha256sum", "--strict", "-c", "SHA256SUMS")
    check(CURRENT.resolve() == (WEB if action in ("confirm", "verify") else PREVIOUS), "web version changed")
    if action == "prepare":
        prepare()
    run("sha256sum", "--strict", "-c", "SHA256SUMS", cwd=WEB)
    if NAVIGATION:
        check_gateway_access()
    if GLOBE:
        run("sha256sum", "--strict", "-c", "SHA256SUMS", cwd=PREVIOUS)
    run("diff", "-qr", WEB / "public", (STAGE if GLOBE else PREVIOUS) / "public")
    run("cmp", PREVIOUS / SERVICE, WEB / SERVICE)
    run("cmp", WEB / SERVICE, Path("/etc/systemd/system") / SERVICE)
    run("cmp", (PREVIOUS if GLOBE and not COGNITION else STAGE) / "clusterpilot-web", WEB / "clusterpilot-web")
    if COGNITION:
        run("cmp", STAGE / "clusterpilot-cognition", WEB / "clusterpilot-cognition")
        path = GRAPH / "project.json"
        check(not GRAPH.is_symlink() and GRAPH.is_dir() and not path.is_symlink() and path.is_file()
              and path.stat().st_nlink == 1 and path.stat().st_uid == GRAPH.stat().st_uid == POLICY.stat().st_uid
              and not (GRAPH.stat().st_mode | path.stat().st_mode) & 0o077, "unexpected projection")
        run("cmp", STAGE / "project.json", path)
    if ORGANIZED:
        check_inventory_upgrade()
        check(not (WEB / "enrollment.json").is_symlink(), "unexpected enrollment copy")
        run("cmp", PREVIOUS / "enrollment.json", WEB / "enrollment.json")
    if INVENTORY or ORGANIZED:
        run("cmp", STAGE / "clusterpilot-services", WEB / "clusterpilot-services")
        current_catalog = CURRENT_CATALOG or (SPLIT and action in ("confirm", "verify"))
        folder = POLICY.parent / ("inventory-26" if current_catalog else "inventory-21")
        db = folder / "services.sqlite"
        check(folder.is_dir() and not folder.is_symlink() and db.is_file() and not db.is_symlink()
              and db.stat().st_nlink == 1 and folder.stat().st_uid == db.stat().st_uid == POLICY.stat().st_uid
              and not (folder.stat().st_mode | db.stat().st_mode) & 0o077, "private inventory")
    if action == "rehearse":
        split_inventory(False)
    if action == "activate":
        if ADMIN:
            check(not os.path.lexists(ADMIN_CONF), "existing UI override")
            idle_chat()
        if SPLIT:
            check(not os.path.lexists(ready) and not os.path.lexists(POLICY.parent / "inventory-26"),
                  "review existing inventory before retry")
        if PROFILES:
            idle_chat()
            check_admin_ui()
        protect()
        try:
            if ADMIN:
                run("systemctl", "stop", SERVICE)
                idle_chat()
                admin_ui(True)
                check_admin_ui()
            if SPLIT:
                run("systemctl", "stop", SERVICE)
                split_inventory(True)
            if DELIVERY:
                install_status()
            if PUBLICATION:
                install_projection()
            if REVIEW:
                change_catalog()
            switch(WEB)
        except BaseException:
            main("rollback")
            raise
    if action in ("confirm", "verify", "activate"):
        if ADMIN or PROFILES:
            check_admin_ui()
        if REVIEW or GLOBE:
            check(live_catalog() == catalogs()[1], "unexpected current inventory")
        if PUBLICATION or REVIEW or GLOBE:
            check_projection(action != "verify")
        if DELIVERY or PUBLICATION or REVIEW or GLOBE:
            check_status()
        run("systemctl", "is-active", SERVICE)
        check(Path("/proc/" + subprocess.check_output(
            ["systemctl", "show", "-p", "MainPID", "--value", SERVICE], text=True
        ).strip() + "/exe").resolve() == WEB / "clusterpilot-web", "unexpected running version")
    if action == "confirm":
        unprotect()
        if SPLIT:
            try:
                ready.touch(mode=0o644, exist_ok=False)
            except OSError:
                main("rollback")
                raise


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("action", choices=("prepare", "rehearse", "activate", "await-reports", "confirm", "rollback", "verify"))
    args = p.parse_args()
    try:
        if (SPLIT or ADMIN or PROFILES) and args.action in ("activate", "confirm", "rollback"):
            # Queue a simultaneous timeout behind the active switch or confirmation.
            lock = os.open(STAGE, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
            fcntl.flock(lock, fcntl.LOCK_EX)
        main(args.action)
        print("gateway", args.action, "OK")
    except (OSError, ValueError, TypeError, subprocess.SubprocessError) as exc:
        raise SystemExit("gateway operation failed: " + type(exc).__name__) from None
