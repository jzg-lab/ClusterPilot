"""Run the extracted Mac workspace from a fresh home without a developer checkout."""
from contextlib import contextmanager
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import tarfile
import tempfile

from pilot_fixture import git


@contextmanager
def launch(home, *args):
    app = home / "ClusterPilot/ClusterPilot.command"
    with subprocess.Popen([app, "--no-open", *args], cwd=home,
                          env={"PATH": "/usr/bin:/bin", "HOME": str(home), "TMPDIR": str(home)},
                          stdout=subprocess.PIPE, text=True, start_new_session=True) as child:
        try:
            assert "ClusterPilot" in child.stdout.readline()
            entry = Path(child.stdout.readline().strip())
            assert entry.parent.parent == home and entry.stat().st_mode & 0o777 == 0o600
            address = re.search(r'url=http://127\.0\.0\.1:(\d+)/([^"]*)"', entry.read_text())
            port, suffix = address.groups()
            assert re.fullmatch(r"#[0-9a-f]{32}" if args else r"\?view=atlas", suffix)

            def request(data=None, key="", expected=200):
                http = HTTPConnection("127.0.0.1", int(port), timeout=10)
                if data is None:
                    http.request("GET", "/")
                else:
                    http.request("POST", "/rpc", json.dumps(data),
                                 {"Origin": f"http://127.0.0.1:{port}", "Content-Type": "application/json",
                                  "X-Workspace-Key": key})
                reply = http.getresponse()
                body = reply.read()
                http.close()
                assert reply.status == expected
                return body

            html = request()
            assert b"ClusterPilot" in html and b"lab-button" not in html
            if args:
                request("workspace", expected=403)
            yield lambda obj: json.loads(request(obj, suffix[1:] if args else ""))
        finally:
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGINT)
                child.wait(timeout=10)
        assert not entry.exists()


with tempfile.TemporaryDirectory(prefix="clusterpilot package ") as directory:
    home = Path(directory).resolve()
    archive = Path(sys.argv[1]).resolve()
    with tarfile.open(archive) as package:
        paths = {"ClusterPilot", "ClusterPilot/bin", "ClusterPilot/使用说明.txt", "ClusterPilot/ClusterPilot.command",
                 "ClusterPilot/打开本机项目.command", "ClusterPilot/bin/clusterpilot", "ClusterPilot/bin/serve_checkout.sh"}
        for item in package:
            paths.remove(item.name)
            assert item.isfile() or item.isdir()
            assert item.uid == item.gid == 0 and not any("xattr" in k for k in item.pax_headers)
        assert not paths
    subprocess.run(["tar", "-xzf", archive, "-C", home], check=True)
    project = home / "样本 project"
    project.mkdir()
    git(project, "init", "-q", "-b", "main")
    git(project, "commit", "-q", "--allow-empty", "-m", "local")
    commit = git(project, "rev-parse", "HEAD")
    with launch(home) as call:
        assert call("workspace")["demo"]
    with launch(home, "--local", project) as call:
        board = call({"pilot": {"action": "board"}})
        assert board["local_checkout"] and not board["tasks"] and board["assistant"] is None
        copy, = board["copies"]
        task = call({"pilot": {"action": "run", "at": board["at"],
                               "copy": copy["id"], "generation": copy["generation"]}})
        assert task["result"]["version"]["commit"] == commit
    with launch(home, "--local", project) as call:
        previous, = call({"pilot": {"action": "board"}})["tasks"]
        assert previous["task"] == task["status"]["task"]
    assert git(project, "status", "--porcelain") == ""
    print("Workspace archive OK: atlas, private launch, read-only Git HEAD, restart and cleanup")
