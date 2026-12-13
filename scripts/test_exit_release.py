"""Exercise the exact catalog change in private files without system access."""
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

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
