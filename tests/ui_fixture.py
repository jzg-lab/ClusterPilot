"""Serve the real owner HTTP handler with temporary fixtures and no models."""

import sys
import time
from datetime import datetime, timezone
from pathlib import Path
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "ui"))
import server
import peer_history


class LocalChat:
    def __init__(self):
        self.turns = []

    def send(self, data):
        self.turns.append(dict(data, state="done", reply="测试已收到请求引用"))

    def history(self):
        return {"turns": self.turns}


with TemporaryDirectory() as tmp, server.ThreadingHTTPServer(("127.0.0.1", 0), server.UI) as httpd:
    server.DIRECTORY = Path(tmp)
    server.DIRECTORY.joinpath("device-names.json").write_text('{"C":"东京 C"}')
    server.PEER_SNAPSHOT = server.DIRECTORY / "peer.json"
    server.PEER_SNAPSHOT.write_text('[{"ipv4":"10.8.0.3","cost":"relay(2)"}]')
    peer_history.HISTORY = server.DIRECTORY / "receipt.json"
    event = dict(
        peer_history.SCOPE,
        action="hostname",
        target_version=2,
        request_id="3" * 32,
        state="matching_sample",
        sampled_at="2026-12-12T14:20:00.010000000Z",
        recorded_at="2026-12-12T14:20:00.040000000Z",
    )
    import json

    peer_history.HISTORY.write_text(
        json.dumps(
            peer_history.project(
                [
                    event,
                    dict(
                        event,
                        action="resources",
                        request_id="4" * 32,
                        state="target_missing",
                        sampled_at=None,
                        target_version=None,
                    ),
                ]
            )
        )
    )
    server.INVENTORY_TOKEN = server.DIRECTORY / "inventory.token"
    server.INVENTORY_TOKEN.write_text("test-inventory")
    node = dict(id="C", kind="server", agents=["management"], private_host="c.invalid", private_ip="10.8.0.3")
    node["resource_agents"] = ["management"]
    issued = int(time.time())-120
    node["read_windows"] = [dict(scope=dict(source="B",node="C",version=2,agent="observer",read_resources=True,
                                              read_hostname=True), confirmed_unix=issued,read_until_unix=issued+604800,
                                  confirmed_id="6"*32,result="ok")]
    node["projects"] = [{"project":"ClusterPilot","node":"C"}]

    def controller(path, credential=None):
        if path == "/v1/inventory" and credential == "test-inventory":
            return [
                node.copy(),
                dict(id="B", kind="server", agents=[], private_host="b.invalid", private_ip="10.8.0.2"),
            ]
        if path == "/v1/nodes/C/projects/ClusterPilot/history":
            stamp = datetime.now(timezone.utc).isoformat()
            return dict(node="C",project="ClusterPilot",source="A",agent="management",rows=[
                dict(at=stamp,request_id="5"*32,result="ok",sampled_at=stamp,change="both_changed",
                     revision={"branch":"feature/测试","commit":"f"*40},previous_request_id="3"*32),
                dict(at=stamp,request_id="4"*32,result="request_expired"),
                dict(at=stamp,request_id="3"*32,result="ok",sampled_at=stamp,change="first",
                     revision={"branch":"main","commit":"7"*40})])
        if path == "/v1/nodes/C/projects/ClusterPilot/revision":
            return dict(node="C",project="ClusterPilot",revision={"branch":"feature/测试", "commit":"f"*40},
                        sampled_at=datetime.now(timezone.utc).isoformat(),request_id="5"*32)
        if path == "/v1/nodes/C/resources":
            stamp = datetime.now(timezone.utc).isoformat()
            result = dict(
                request_id="b" * 32,
                sampled_at=stamp,
                node="C",
                resources=dict(
                    os="linux",
                    arch="x86_64",
                    cpu_threads=1,
                    memory_total_bytes=2**30,
                    memory_available_bytes=2**29,
                    disk_total_bytes=2**34,
                    disk_available_bytes=2**30,
                ),
            )
            node["capacity"] = dict(
                result, action="resources", at=stamp, result="ok", agent="management", source="A"
            )
            return result
        if path.startswith("/v1/candidates?") and "disk_mib=4096" in path:
            return {"source": "A", "agent": "management", "nodes": [dict(node["capacity"], reason="disk")]}
        if path == "/v1/nodes/C/hostname":
            result = dict(
                request_id="a" * 32, hostname="验证节点", sampled_at="2026-12-12T14:20:00Z", node="C"
            )
            node["latest"] = dict(result, result="ok", agent="management", source="A")
            node["last_success"] = result["sampled_at"]
            return result
        raise RuntimeError(path)

    server.controller = controller
    httpd.authority = "127.0.0.1:" + str(httpd.server_port)
    httpd.secret = "local-demo"
    httpd.chat = LocalChat()
    print("http://" + httpd.authority, flush=True)
    httpd.serve_forever()
