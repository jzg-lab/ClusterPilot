"""Serve the real owner HTTP handler with temporary fixtures and no models."""

import os
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from datetime import datetime, timezone
from pathlib import Path
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "ui"))
import server
import peer_history


class LocalChat:
    def __init__(self):
        self.turns = []

    def send(self, data, *, pairing=False, services=""):
        self.turns.append(dict(data, state="done", reply="测试已收到请求引用"))

    def history(self):
        return {"turns": self.turns, "supports_selection": True}


with TemporaryDirectory() as tmp:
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
        if path == "/v1/nodes":
            return [node.copy(), dict(id="B", kind="server", agents=[], private_host="b.invalid", private_ip="10.8.0.2")]
        if path == "/v1/projects":
            return [{"project":"ClusterPilot","node":"C"}]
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
    if "--rust" not in sys.argv:
        with ThreadingHTTPServer(("127.0.0.1", 0), server.UI) as httpd:
            httpd.authority = "127.0.0.1:" + str(httpd.server_port)
            httpd.secret = "local-demo"
            httpd.chat = LocalChat()
            print("http://" + httpd.authority, flush=True)
            httpd.serve_forever()
    else:
        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                path = self.path
                token = self.headers.get("Authorization", "")
                expected = "Bearer test-inventory" if path == "/v1/inventory" else "Bearer test-controller"
                if token != expected:
                    body, status = b'{"error":"unauthorized"}', 401
                else:
                    try:
                        result = controller(path, "test-inventory" if path == "/v1/inventory" else "test-controller")
                        body, status = json.dumps(result, ensure_ascii=False).encode(), 200
                    except Exception:
                        body, status = b'{"error":"not found"}', 404
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            def log_message(self, *_args):
                pass

        control = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=control.serve_forever, daemon=True).start()
        def free_port():
            import socket
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                return sock.getsockname()[1]
        app_port = free_port()
        root = Path(tmp)
        (root / "controller.token").write_text("test-controller")
        (root / "controller.token").chmod(0o600)
        (root / "inventory.token").write_text("test-inventory")
        (root / "inventory.token").chmod(0o600)
        (root / "ui.token").write_text("local-demo-token-with-more-than-32-bytes")
        (root / "ui.token").chmod(0o600)
        binary = Path(os.environ.get("CLUSTERPILOT_UI_BIN", Path(__file__).resolve().parents[1] / "web-rs/target/release/clusterpilot-ui"))
        env = {**os.environ,
            "CLUSTERPILOT_UI_PORT": str(app_port),
            "CLUSTERPILOT_UI_TOKEN_FILE": str(root / "ui.token"),
            "CLUSTERPILOT_UI_ASSET_DIR": str(Path(__file__).resolve().parents[1] / "ui"),
            "CLUSTERPILOT_CONTROLLER_PORT": str(control.server_port),
            "CLUSTERPILOT_AGENT_TOKEN_FILE": str(root / "controller.token"),
            "CLUSTERPILOT_INVENTORY_TOKEN_FILE": str(root / "inventory.token"),
            "CLUSTERPILOT_PEER_SNAPSHOT": str(root / "peer.json"),
            "CLUSTERPILOT_RECEIPTS_FILE": str(root / "receipt.json"),
            "PI_CODING_AGENT_DIR": str(root / "agent")}
        process = subprocess.Popen([str(binary)], cwd=root, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        import socket
        try:
            deadline = time.monotonic() + 20
            while time.monotonic() < deadline:
                if process.poll() is not None:
                    raise RuntimeError("Rust UI backend stopped during startup")
                try:
                    with socket.create_connection(("127.0.0.1", app_port), timeout=.1):
                        break
                except OSError:
                    time.sleep(.1)
            else:
                raise RuntimeError("Rust UI backend did not listen")
            print(f"http://127.0.0.1:{app_port}/?view=devices", flush=True)
            if "--parent-pipe" in sys.argv:
                sys.stdin.read(1)
            else:
                process.wait()
        finally:
            process.terminate()
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=3)
            control.shutdown()
