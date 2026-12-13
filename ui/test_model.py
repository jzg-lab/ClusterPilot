import json
from io import BytesIO
import os
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import patch
from urllib.error import HTTPError, URLError
import socket
from http.server import BaseHTTPRequestHandler, HTTPServer

from pi_config import configure, ConfigError, model_input, probe, resolve_input


class Reply(BaseHTTPRequestHandler):
    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        ok = self.path == "/v1/chat/completions" and data["model"] == "local" and self.headers["Authorization"] == "Bearer !test$key"
        self.send_response(200 if ok else 401)
        self.end_headers()
        self.wfile.write(b'{"choices":[{"message":{"role":"assistant","content":"OK"}}]}')

    def log_message(self, *args):
        pass


class ModelConfigTest(unittest.TestCase):
    def test_probe_then_save(self):
        server = HTTPServer(("127.0.0.1", 0), Reply)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        data = dict(endpoint=f"http://127.0.0.1:{server.server_port}", model="local", key="!test$key")
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            (path / "settings.json").write_text('{"theme":"dark"}')
            with self.assertRaises(ConfigError):
                configure(path, "test", dict(data, key="invalid"))
            configure(path, "test", data)
            self.assertFalse((path / "models.json").exists())
            configure(path, "save", data)
            settings = json.loads((path / "settings.json").read_text())
            models = json.loads((path / "models.json").read_text())
            self.assertEqual(models["providers"][settings["defaultProvider"]]["baseUrl"], data["endpoint"] + "/v1")
            self.assertEqual(settings["theme"], "dark")
            self.assertEqual(configure(path, "status", {})["model"], "local")
            self.assertEqual(models["providers"][settings["defaultProvider"]]["apiKey"], "$!test$$key")
            self.assertEqual(os.stat(path / "models.json").st_mode & 0o777, 0o600)

    def test_saved_credentials_are_reused_without_returning_the_secret(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            path.joinpath("settings.json").write_text(json.dumps({
                "defaultProvider": "clusterpilot-0123456789abcdef",
                "defaultModel": "local",
            }))
            path.joinpath("models.json").write_text(json.dumps({"providers": {
                "clusterpilot-0123456789abcdef": {
                    "api": "openai-completions", "baseUrl": "https://model.example/v1",
                    "apiKey": "saved$$key", "models": [{"id": "local"}],
                }
            }}))
            status = configure(path, "status", {})
            self.assertEqual(status["endpoint"], "https://model.example/v1")
            self.assertTrue(status["hasSavedKey"])
            endpoint, model, key = resolve_input(path, {
                "endpoint": "https://model.example/v1", "model": "local", "key": "",
            })
            self.assertEqual((endpoint, model, key), ("https://model.example/v1", "local", "saved$key"))

    def test_network_and_protocol_diagnostics(self):
        with patch("pi_config.request.build_opener") as opener:
            call = opener.return_value.open
            call.side_effect = URLError(socket.gaierror())
            with self.assertRaisesRegex(ConfigError, "域名"):
                probe("https://model.example/v1", "local", "test-key")
            call.side_effect = None
            response = call.return_value.__enter__.return_value
            for mime, body, expected in [
                ("text/event-stream", b"data: {}", "SSE"),
                ("text/html", b"<html>", "网页"),
                ("application/json", b"{}", "choices"),
                ("application/json", b"", "为空"),
            ]:
                response.headers.get_content_type.return_value = mime
                response.read.return_value = body
                with self.assertRaisesRegex(ConfigError, expected):
                    probe("https://model.example/v1", "local", "test-key")

    def test_api_base_url(self):
        host = "https://api.ciyuan.fast"
        for supplied, expected in [("", "/v1"), ("/", "/v1"), ("/v1/", "/v1"),
                                   ("/proxy/api/", "/proxy/api"), ("/chat/completions", ""),
                                   ("/custom/v1/chat/completions/", "/custom/v1")]:
            with self.subTest(path=supplied):
                base, _, _ = model_input(dict(endpoint=host + supplied, model="m", key="k"))
                self.assertEqual(base, host + expected)

    def test_gateway_rejection(self):
        ray = "0123456789abcdef-HKG"
        headers = {"Server": "cloudflare", "CF-Ray": ray}
        denied = HTTPError("https://provider.example", 403, "Forbidden", headers, BytesIO(b"error code: 1010"))
        with patch("pi_config.request.build_opener") as opener:
            opener.return_value.open.side_effect = denied
            with self.assertRaisesRegex(ConfigError, "1010.*" + ray):
                probe("https://provider.example/v1", "local", "test-key")
