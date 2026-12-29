"""Loopback web UI for the Pi account on controller A."""
import hashlib
import hmac
import json
import os
from pathlib import Path
import secrets
import socket
import re
import time
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib import request, error
from urllib.parse import urlencode

from pi_chat import Chat
from peer_history import load_history
from pi_config import ConfigError, NoRedirect, configure, read_object, resolve_input, write_private

ROOT = Path(__file__).resolve().parent
CONTROLLER = request.build_opener(request.ProxyHandler({}), NoRedirect)
PEER_SNAPSHOT = Path("/run/clusterpilot-peers/list.json")
INVENTORY_TOKEN = Path("/etc/clusterpilot/inventory.token")
DIRECTORY = Path(os.environ.get("PI_CODING_AGENT_DIR", "/var/lib/clusterpilot-agent"))


DEFAULT_NAMES = {"A": "中控 A", "B": "节点 B"}
names_lock = threading.Lock()


def device_names(directory, changes, allowed=DEFAULT_NAMES):
    path = directory / "device-names.json"
    with names_lock:
        names = DEFAULT_NAMES | read_object(path)
        if changes:
            node = changes.get("node")
            name = changes.get("name")
            if not isinstance(node, str) or node not in allowed or not isinstance(name, str):
                raise ConfigError("请选择有效设备并填写名称。")
            name = name.strip()
            if not 1 <= len(name) <= 48 or not name.isprintable():
                raise ConfigError("名称须为 1 至 48 个可显示字符。")
            names[node] = name
            write_private(path, names)
        return names


def controller(path, token=None):
    token = token or Path(os.environ.get("CLUSTERPILOT_AGENT_TOKEN_FILE", "/etc/clusterpilot/agent.token")).read_text().strip()
    port = int(os.environ.get("CLUSTERPILOT_CONTROLLER_PORT", "7410"))
    if not 1 <= port <= 65535:
        raise ConfigError("本机调用端口无效。")
    call = request.Request(f"http://127.0.0.1:{port}" + path, headers={"Authorization": "Bearer " + token})
    try:
        with CONTROLLER.open(call, timeout=12) as response:
            return json.load(response)
    except error.HTTPError as exc:
        with exc:
            return json.load(exc)
    except (TimeoutError, error.URLError, ConnectionError) as exc:
        raise ConfigError("未收到本机调用服务的回复，无法确认本次请求的结果。") from exc


def peer_snapshot(path):
    try:
        with path.open() as source:
            stamp = os.fstat(source.fileno()).st_mtime
            if not 0 <= time.time() - stamp < 18:
                return None, None
            rows = json.load(source)
            if not isinstance(rows, list) or any(
                not isinstance(row, dict) or not isinstance(row.get("ipv4"), str)
                or not isinstance(row.get("cost"), str) for row in rows
            ):
                return None, None
            return {row["ipv4"]: row["cost"] for row in rows}, int(stamp)
    except (OSError, ValueError):
        return None, None


def inventory():
    credential = INVENTORY_TOKEN.read_text().strip()
    nodes = controller("/v1/inventory", credential)
    if not isinstance(nodes, list):
        raise ConfigError("无法读取 A 的设备目录。")
    if any(not isinstance(node, dict) or node.get("source", "A") != "A" for node in nodes):
        raise ConfigError("设备目录与 A 的观察来源不一致。")
    observed, observed_at = peer_snapshot(PEER_SNAPSHOT)
    for node in nodes:
        node["link"] = "unknown"
        if observed is not None:
            try:
                cost = observed.get(node.get("private_ip") or socket.gethostbyname(node["private_host"]))
                if cost == "p2p":
                    node["link"] = "direct"
                elif cost and cost.startswith("relay"):
                    node["link"] = "relay"
                elif cost:
                    node["link"] = "visible"
                else:
                    node["link"] = "absent"
            except OSError:
                pass
    return {"nodes": nodes, "peer_history": load_history(nodes),
            "names": device_names(DIRECTORY, {}), "at": int(time.time()),
            "observed_at": observed_at, "source": "A", "agent": "management"}


def proof(secret, data, expires):
    raw = json.dumps([data, expires], sort_keys=True).encode()
    return hmac.new(secret.encode(), raw, hashlib.sha256).hexdigest()


class UI(BaseHTTPRequestHandler):
    def reply(self, status, data, content_type="application/json; charset=utf-8"):
        if not isinstance(data, bytes):
            data = json.dumps(data, ensure_ascii=False).encode()
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("X-Frame-Options", "DENY")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Content-Security-Policy", "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'")
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass

    def do_GET(self):
        files = {"/": ("index.html", "text/html; charset=utf-8"),
                 "/style.css": ("style.css", "text/css; charset=utf-8"),
                 "/static/app.js": ("static/app.js", "text/javascript; charset=utf-8"),
                 "/static/scene.js": ("static/scene.js", "text/javascript; charset=utf-8")}
        path = self.path.partition("?")[0]
        if self.headers.get("Host") != self.server.authority or path not in files:
            return self.reply(404, {})
        name, mime = files[path]
        try:
            content = (ROOT / name).read_bytes()
        except FileNotFoundError:
            return self.reply(404, {"error": "缺少前端文件，请先构建用户展示与交互页。"})
        self.reply(200, content, mime)

    def do_POST(self):
        server = self.server
        if (self.headers.get("Host") != server.authority or self.headers.get("Origin") != "http://" + server.authority
                or not secrets.compare_digest(self.headers.get("Authorization", "").encode(), ("Bearer " + server.secret).encode())):
            return self.reply(403, {"error": "请从此 Mac 的专用入口重新打开页面。"})
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if not 0 < length <= 16384 or self.headers.get_content_type() != "application/json":
                raise ValueError()
            data = json.loads(self.rfile.read(length))
            if not isinstance(data, dict):
                raise ValueError()
            if self.path == "/api/chat/send":
                server.chat.send(data, pairing=self.headers.get("X-ClusterPilot-Pairing") == "1",
                                 services=self.headers.get("X-ClusterPilot-Services", ""))
                return self.reply(202, {"accepted": True})
            if self.path == "/api/chat":
                return self.reply(200, server.chat.history())
            if self.path == "/api/inventory":
                return self.reply(200, inventory())
            if self.path == "/api/names":
                allowed = DEFAULT_NAMES
                if data and data.get("node") not in DEFAULT_NAMES:
                    allowed = {n["id"] for n in inventory()["nodes"]}
                return self.reply(200, device_names(DIRECTORY, data, allowed))
            if self.path == "/api/status":
                return self.reply(200, configure(DIRECTORY, "status", {}))
            if self.path == "/api/nodes":
                return self.reply(200, controller("/v1/nodes"))
            if self.path == "/api/projects" and not data:
                return self.reply(200, controller("/v1/projects"))
            if self.path in ("/api/revision", "/api/projects"):
                if set(data) != {"node", "project"} or not all(
                        isinstance(v, str) and re.fullmatch(r"[A-Za-z0-9_-]{1,64}", v) for v in data.values()):
                    raise ConfigError("项目或节点编号无效。")
                action = "revision" if self.path == "/api/revision" else "history"
                path = f"/v1/nodes/{data['node']}/projects/{data['project']}/{action}"
                return self.reply(200, controller(path))
            if self.path == "/api/candidates":
                if (set(data) - {"cpu_threads", "memory_mib", "disk_mib", "arch", "os"}
                        or any(not isinstance(v, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", v)
                               for v in data.values())):
                    raise ConfigError("请核对筛选条件。")
                return self.reply(200, controller("/v1/candidates?" + urlencode(data)))
            if self.path in {"/api/hostname", "/api/resources"}:
                node = data.get("node", "B")
                if not isinstance(node, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", node):
                    raise ConfigError("节点编号无效。")
                return self.reply(200, controller("/v1/nodes/" + node + "/" + self.path.split("/")[-1]))
            ticket = data.pop("ticket", {})
            if set(data) != {"endpoint", "model", "key"} or any(not isinstance(v, str) for v in data.values()):
                raise ValueError()
            if self.path in {"/api/test", "/api/save"} and data["key"] == "":
                _, _, data["key"] = resolve_input(DIRECTORY, data)
            if self.path == "/api/test":
                configure(DIRECTORY, "test", data)
                expires = int(time.time()) + 600
                return self.reply(200, {"expires": expires, "digest": proof(server.secret, data, expires)})
            if self.path == "/api/save":
                expires = ticket.get("expires", 0)
                if (type(expires) is not int or expires < time.time() or
                        not secrets.compare_digest(str(ticket.get("digest", "")).encode(), proof(server.secret, data, expires).encode())):
                    raise ConfigError("配置已修改或测试已过期，请重新测试。")
                return self.reply(200, configure(DIRECTORY, "save", data))
            return self.reply(404, {})
        except ConfigError as exc:
            self.reply(400, {"error": str(exc)})
        except (ValueError, TypeError, AttributeError, OSError, KeyError):
            self.reply(400, {"error": "请求或 A 的配置响应无效。请检查后重试。"})


if __name__ == "__main__":
    httpd = ThreadingHTTPServer(("127.0.0.1", 7412), UI)
    httpd.authority = "127.0.0.1:7412"
    httpd.secret = Path(os.environ["CLUSTERPILOT_UI_TOKEN_FILE"]).read_text().strip()
    if len(httpd.secret) < 32:
        raise SystemExit("Invalid UI token file")
    httpd.chat = Chat(DIRECTORY)
    httpd.serve_forever()
