"""Exercise both halves of the observer with a fake selector and a loopback agent."""
from contextlib import contextmanager
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, HTTPServer
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch

import observer


class Observer(unittest.TestCase):
    def test_isolation(self):
        for question in ("", "a" * 257, "<|im_start|>", "text\nignored"):
            with self.assertRaises(ValueError):
                observer.choose(Path("cli"), Path("model"), question)
        engine = Path("/opt/model/cli")
        with patch.object(subprocess, "run") as run:
            run.return_value.returncode = 0
            run.return_value.stdout = b"hostname [end of text]\n"
            with patch.dict(os.environ, {"CREDENTIALS_DIRECTORY": "/not-for-model"}):
                self.assertEqual(observer.choose(engine, Path("model"), "主机名"), "hostname")
                with patch.object(sys, "argv", ["test", "plan", "--engine", "cli", "--model", "file"]):
                    with self.assertRaises(ValueError):
                        observer.main()
            opts, kwargs = run.call_args
            self.assertNotIn("主机名", str(opts))
            self.assertNotIn("CREDENTIALS_DIRECTORY", kwargs["env"])
            self.assertTrue(kwargs["input"].endswith(b"assistant\n\n"))
            self.assertEqual(observer.choose(engine, Path("model"), "change configuration"), "decline")
            run.return_value.stdout = b"hostname with arguments"
            with self.assertRaises(ValueError):
                observer.choose(engine, Path("model"), "hostname")

    def test_only_allowed_plans(self):
        plan = dict(action="hostname", inference_ms=5)
        self.assertEqual(observer.read_plan(json.dumps(plan), ["hostname"]), plan)
        for override in (dict(action="resources"), dict(action="restart"), dict(node="D"),
                         dict(inference_ms=True), dict(inference_ms=-1), dict(action="x" * 300)):
            with self.assertRaises(ValueError):
                observer.read_plan(json.dumps({**plan, **override}), ["hostname"])
        with patch.object(observer, "execute") as execute, patch.object(
            sys, "argv", ["test", "read", "--allow", "hostname", "--node", "C"]
        ), patch.object(sys, "stdin", io.StringIO('{"action":"decline","inference_ms":2}')), patch(
            "sys.stdout", new_callable=io.StringIO
        ):
            observer.main()
            execute.assert_not_called()

    @contextmanager
    def server(self, grants, sample):
        paths = []

        class Reply(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(handler):
                paths.append(handler.path)
                if handler.headers.get("Authorization") != "Bearer " + "7"*64:
                    return handler.send_error(401)
                handler.send_response(200)
                handler.end_headers()
                obj = grants if handler.path == "/v1/nodes" else sample
                handler.wfile.write(json.dumps(obj).encode())

        with tempfile.TemporaryDirectory() as tmp, HTTPServer(("127.0.0.1", 0), Reply) as server:
            agent = Path(tmp) / "agent"
            agent.write_text("7"*64)
            thread = threading.Thread(target=server.serve_forever, kwargs=dict(poll_interval=0.01))
            thread.start()
            try:
                yield server.server_port, agent, paths
            finally:
                server.shutdown()
                thread.join()

    def test_loopback_and_redaction(self):
        grants = dict(agent="observer", nodes=["C"], resource_nodes=["C"])
        sample = dict(request_id="4"*32, node="C", hostname="fixture",
                      sampled_at=datetime.now(timezone.utc).isoformat())
        with self.server(grants, sample) as (port, agent, paths):
            for target, action in (("X", "hostname"), ("C", "revision"), ("../C", "resources")):
                with self.assertRaises(ValueError):
                    observer.execute(target, action, port, agent)
            self.assertEqual(paths, ["/v1/nodes"])
            result = observer.execute("C", "hostname", port, agent)
            self.assertEqual(result["request_id"], sample["request_id"])
            self.assertNotIn("hostname", result)
            self.assertEqual(paths[-1], "/v1/nodes/C/hostname")
            sample["resources"] = dict(cpu_threads=1)
            self.assertEqual(observer.execute("C", "resources", port, agent, summary=False)["resources"],
                             sample["resources"])
            sample["sampled_at"] = (datetime.now(timezone.utc) - timedelta(minutes=5)).isoformat()
            with self.assertRaises(ValueError):
                observer.execute("C", "resources", port, agent)
            grants["agent"] = "different"
            with self.assertRaises(ValueError):
                observer.execute("C", "hostname", port, agent)
            self.assertEqual(paths[-1], "/v1/nodes")
