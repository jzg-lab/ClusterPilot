"""Disposable Git copies for the service discovery regression. No live workspace."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from pilot_mcp import BIN, Client


def command(*args):
    raw = subprocess.check_output([BIN, "pilot", *map(str, args)], timeout=20)
    return json.loads(raw)


def git(path, *args):
    # Fixtures are disposable. Do not fetch, run hooks, sign or load user Git configuration.
    env = {"PATH": os.environ["PATH"], "HOME": str(path), "GIT_CONFIG_NOSYSTEM": "1",
           "GIT_CONFIG_GLOBAL": os.devnull, "GIT_ALLOW_PROTOCOL": "file",
           "GIT_AUTHOR_DATE": "2026-12-01T12:00:00+00:00",
           "GIT_COMMITTER_DATE": "2026-12-01T12:00:00+00:00"}
    return subprocess.check_output(["git", "-c", "core.hooksPath=" + os.devnull,
                                    "-c", "user.name=Pilot", "-c", "user.email=pilot@example.invalid",
                                    "-C", path, *args], env=env, text=True, timeout=30).strip()


def synthetic(root):
    copies = []
    for side, name in (("a", "灯塔"), ("b", "远帆")):
        path = root / side
        path.mkdir()
        git(path, "init", "-q", "-b", "main")
        git(path, "commit", "-q", "--allow-empty", "-m", "fixture " + side)
        copies.append({"path": str(path), "name": name, "release": side == "b"})
    register(root, copies, project="海风画册", dependency="素材库",
             host="青岛机房", relay="白鹭中继", relay_builds=False)


def register(root, copies, **fields):
    path = root / "registration.json"
    path.write_text(json.dumps(dict(fields, copies=copies), ensure_ascii=False))
    return command("init", root / "workspace", path)


@contextmanager
def isolated():
    with tempfile.TemporaryDirectory(prefix="cp-discovery-") as tmp:
        root = Path(tmp).resolve()
        synthetic(root)
        yield root


def grant(root, label, scope, ttl=600):
    path = root / (label + ".grant")
    command("grant", root / "workspace", label, scope, ttl, path)
    assert path.stat().st_mode & 0o777 == 0o600
    return path


def connect(root, label, scope, ttl=600):
    return Client(root / "workspace", grant(root, label, scope, ttl))


def log(root, task):
    return command("log", root / "workspace", task)


def by_actor(root, label):
    rows = command("list", root / "workspace")["tasks"]
    return [log(root, r["task"]) for r in rows if r["actor"] == "agent-" + label]


def ref(response, name):
    matches = [o["ref"] for o in response["objects"] if o["name"] == name]
    assert len(matches) == 1
    return matches[0]
