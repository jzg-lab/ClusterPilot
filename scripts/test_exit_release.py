"""Exercise the exact catalog change in private files without system access."""
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import call, patch

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "deploy/peer/link_gateway.py"


class ExitReleaseTest(unittest.TestCase):
    def setUp(self):
        spec = importlib.util.spec_from_file_location("review_gateway", SCRIPT)
        self.g = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.g)
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.g.STAGE = SCRIPT.parent
        self.g.CATALOG = Path(self.temp.name).resolve() / "catalog.json"
        self.old, self.new = self.g.catalogs()
        self.g.CATALOG.write_bytes(self.old)
        self.g.CATALOG.chmod(0o644)

    def test_upgrade_rollback_and_repeat(self):
        g = self.g
        self.assertEqual(json.loads(self.old)["generation"], 1)
        self.assertEqual(json.loads(self.new)["generation"], 2)
        with patch.object(g, "live_catalog", g.CATALOG.read_bytes):
            g.change_catalog()
            self.assertEqual(g.CATALOG.read_bytes(), self.new)
            self.assertEqual(g.CATALOG.stat().st_mode & 0o777, 0o644)
            g.change_catalog(reverse=True)
            g.change_catalog(reverse=True)
            self.assertEqual(g.CATALOG.read_bytes(), self.old)
            self.assertEqual(list(g.CATALOG.parent.iterdir()), [g.CATALOG])

    def test_no_replacement_of_newer_evidence(self):
        g = self.g
        with patch.object(g, "live_catalog", g.CATALOG.read_bytes):
            (g.CATALOG.parent / "C.json").touch()
            with self.assertRaises(RuntimeError):
                g.change_catalog()
            self.assertEqual(g.CATALOG.read_bytes(), self.old)
            (g.CATALOG.parent / "C.json").unlink()
            g.CATALOG.write_bytes(b"independent change")
            for reverse in (True, False):
                with self.assertRaises(RuntimeError):
                    g.change_catalog(reverse)
            self.assertEqual(g.CATALOG.read_bytes(), b"independent change")


class GatewayProtectionTest(unittest.TestCase):
    def load(self, folder):
        spec = importlib.util.spec_from_file_location("gateway_protection", SCRIPT)
        gateway = importlib.util.module_from_spec(spec)
        gateway.__file__ = str(Path("/opt/clusterpilot-releases") / folder / SCRIPT.name)
        spec.loader.exec_module(gateway)
        return gateway

    def test_only_the_approved_retry_has_a_second_deadline(self):
        for folder, version, times in [
            ("20261223-r17-spaces", "web17-spaces", ["12m"]),
            ("20261223-r18-spaces2", "web18-spaces2", ["12m"]),
            ("20261223-r19-spaces3", "web19-spaces3", ["35m", "12m"]),
            ("20261223-r20-services", "web20-services", ["12m"]),
            ("20261223-r21-inventory", "web21-inventory", ["12m"]),
        ]:
            g = self.load(folder)
            self.assertEqual(g.TIMER, "clusterpilot-protect-" + version)
            previous = "20261223-web19-spaces3" if version == "web20-services" else "20261222-web16-mist"
            if version=="web21-inventory":
                previous = "20261223-web20-services"
            self.assertEqual(g.PREVIOUS.name, previous)
            self.assertEqual(g.WEB.name, "20261223-" + version)
            self.assertEqual(g.GRAPH.name, "cognition-20261223-v4")
            with patch.object(g, "run") as run:
                g.protect()
                self.assertEqual(run.call_count, 2 * len(times))
                for i, delay in enumerate(times):
                    timer = g.PAGE_TIMER if i else g.TIMER
                    start, verify = run.call_args_list[2*i:2*i+2]
                    self.assertIn("--on-active=" + delay, start.args)
                    self.assertIn("--unit=" + timer, start.args)
                    self.assertEqual(start.args[-2:], (g.__file__, "rollback"))
                    self.assertEqual(verify, call("systemctl", "is-active", timer + ".timer"))
                if len(times) == 1:
                    with self.assertRaises(RuntimeError):
                        g.await_reports()

    def test_report_wait_cannot_disable_the_total_deadline(self):
        g = self.load("20261223-r19-spaces3")
        with patch.object(g, "run") as run, patch.object(g, "main") as verify:
            verify.side_effect = RuntimeError("site changed")
            with self.assertRaises(RuntimeError):
                g.await_reports()
            run.assert_not_called()
            verify.side_effect = None
            g.await_reports()
            verify.assert_called_with("verify")
            self.assertEqual(run.call_args_list, [
                call("systemctl", "is-active", g.TIMER + ".timer"),
                call("systemctl", "is-active", g.PAGE_TIMER + ".timer"),
                call("systemctl", "stop", g.PAGE_TIMER + ".timer"),
                call("systemctl", "is-active", g.TIMER + ".timer"),
            ])

    def test_confirmation_requires_completed_page_review(self):
        g = self.load("20261223-r19-spaces3")
        with patch.object(g, "run") as run, patch.object(g.subprocess, "check_output") as status:
            for state in ("active", "failed", "deactivating"):
                status.return_value = state
                with self.assertRaises(RuntimeError):
                    g.unprotect()
            run.assert_not_called()
            status.return_value = "inactive\n"
            g.unprotect()
            self.assertEqual(run.call_args_list, [
                call("systemctl", "is-active", g.TIMER + ".timer"),
                call("systemctl", "stop", g.TIMER + ".timer"),
            ])
