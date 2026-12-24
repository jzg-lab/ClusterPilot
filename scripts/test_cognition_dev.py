"""Local development launcher. The separate lab tests live with its viewer."""
import contextlib
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from urllib.parse import unquote, urlsplit

import cognition_dev as dev


class DevelopmentLauncher(unittest.TestCase):
    def test_workspace_modes(self):
        host = "http://127.0.0.1:43210/"
        self.assertEqual(dev.workspace(host, True), ("43210", ""))
        key = "b" * 32
        self.assertEqual(dev.workspace(host + "#" + key, False), ("43210", key))
        for line, atlas in [(host, False), (host + "#" + key, True), (host + "?view=other", True),
                            (host.replace("127.0.0.1", "example.org"), True),
                            (host.replace("43210", "65536"), True), (host + "#invalid", False)]:
            with self.subTest(line=line), self.assertRaises(ValueError):
                dev.workspace(line, atlas)

    def test_no_open_tears_down_when_host_closes(self):
        out = io.StringIO()
        host = '{"sample":{},"reopened":1}\nhttp://127.0.0.1:43210/\n'
        with patch("sys.stdin", io.StringIO(host)), \
                patch.object(dev.webbrowser, "open") as browser, contextlib.redirect_stdout(out):
            dev.launch(atlas=True, auto_open=False)
        browser.assert_not_called()
        lines = out.getvalue().splitlines()
        self.assertTrue(lines[-1].endswith("/?view=atlas"))
        self.assertNotIn("/start#", out.getvalue())
        self.assertNotIn("reopened", out.getvalue())

    def test_workspace_has_no_lab_session(self):
        key = "b" * 32
        url = "http://127.0.0.1:43210/#" + key
        out = io.StringIO()

        def open_entry(uri):
            entry = Path(unquote(urlsplit(uri).path))
            self.assertEqual(entry.stat().st_mode & 0o777, 0o600)
            self.assertIn("url=" + url, entry.read_text())
            return True

        with patch("sys.stdin", io.StringIO(url)), patch.object(dev.webbrowser, "open", side_effect=open_entry) as browser, \
                contextlib.redirect_stdout(out):
            dev.launch(atlas=False, auto_open=True)
        browser.assert_called_once()
        self.assertTrue(browser.call_args.args[0].startswith("file:///"))
        self.assertFalse(Path(unquote(urlsplit(browser.call_args.args[0]).path)).exists())
        self.assertNotIn(key, browser.call_args.args[0])
        self.assertNotIn(key, out.getvalue())

    def test_explicit_lab_requires_complete_absolute_checkout(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            lab = root / "docs/experiments/clusterpilot"
            entry = root / "bench/lab.py"
            entry.parent.mkdir(parents=True)
            entry.touch()
            for bad in (root, "relative"):
                with self.assertRaises(SystemExit):
                    dev.lab_command(bad, False, False)
            admin = lab / "docs/experiments/benchmark/admin.py"
            admin.parent.mkdir(parents=True)
            admin.touch()
            viewer = lab / "scripts/cognition_dev.py"
            viewer.parent.mkdir()
            viewer.touch()
            with self.assertRaises(SystemExit):
                dev.lab_command(root, False, False)
            (root / "docs/experiments/host-split/runs").mkdir(parents=True)
            self.assertEqual(dev.lab_command(root, False, True)[2:], [str(entry), "--workspace", "--no-open"])
            self.assertEqual(dev.lab_command(root, True, False)[2:], [str(entry), "--studio"])


if __name__ == "__main__":
    unittest.main()
