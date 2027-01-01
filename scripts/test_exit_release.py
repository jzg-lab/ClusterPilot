"""Exercise the exact catalog change in private files without system access."""
import base64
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

    def test_only_the_approved_retries_have_a_second_deadline(self):
        for folder, version, times in [
            ("20261223-r17-spaces", "web17-spaces", ["12m"]),
            ("20261223-r18-spaces2", "web18-spaces2", ["12m"]),
            ("20261223-r19-spaces3", "web19-spaces3", ["35m", "12m"]),
            ("20261223-r20-services", "web20-services", ["12m"]),
            ("20261223-r21-inventory", "web21-inventory", ["12m"]),
            ("20261224-r22-groups", "web22-groups", ["12m"]),
            ("20261224-r23-groups2", "web23-groups2", ["35m", "12m"]),
            ("20261224-r24-navigation", "web24-navigation", ["12m"]),
            ("20261224-r25-preview", "web25-preview", ["12m"]),
            ("20261224-r26-catalog", "web26-catalog", ["12m"]),
            ("20261226-r27-paths", "web27-paths", ["12m"]),
            ("20261229-r28-admin", "web28-admin", ["12m"]),
            ("20270101-r29-profiles", "web29-profiles", ["12m"]),
        ]:
            g = self.load(folder)
            self.assertEqual(g.TIMER, "clusterpilot-protect-" + version)
            previous = "20261223-web19-spaces3" if version == "web20-services" else "20261222-web16-mist"
            if version=="web21-inventory":
                previous = "20261223-web20-services"
            if version in ("web22-groups", "web23-groups2"):
                previous = "20261223-web21-inventory"
                self.assertTrue(g.ORGANIZED)
                self.assertFalse(g.INVENTORY)
            if version in ("web24-navigation", "web25-preview", "web26-catalog"):
                previous = "20261224-web22-groups" if version == "web24-navigation" else "20261224-web24-navigation"
                self.assertTrue(g.NAVIGATION and g.ORGANIZED)
                self.assertFalse(g.INVENTORY or g.GROUP_RETRY)
            self.assertEqual(g.SPLIT, version == "web26-catalog")
            self.assertEqual(g.PATHS, version == "web27-paths")
            if g.PATHS:
                previous = "20261224-web26-catalog"
                self.assertTrue(g.NAVIGATION and g.ORGANIZED)
                self.assertFalse(g.INVENTORY or g.REPORT_WAIT)
            self.assertEqual(g.ADMIN, version == "web28-admin")
            if g.ADMIN:
                previous = "20261226-web27-paths"
                self.assertTrue(g.NAVIGATION and g.ORGANIZED)
                self.assertFalse(g.INVENTORY or g.REPORT_WAIT or g.SPLIT)
            if g.PROFILES:
                previous = "20261229-web28-admin"
            self.assertEqual(g.PREVIOUS.name, previous)
            self.assertEqual(g.WEB.name, folder[:9] + version)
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

    def test_groups_reuse_the_existing_inventory_and_enrollment(self):
        for folder in ("20261224-r22-groups", "20261224-r24-navigation", "20261224-r25-preview",
                       "20261224-r26-catalog", "20261226-r27-paths", "20261229-r28-admin", "20270101-r29-profiles"):
            with self.subTest(folder):
                self.check_reuse(self.load(folder))

    def check_reuse(self, g):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            g.RELEASES = root
            g.STAGE, g.PREVIOUS, g.WEB = [root / name.name for name in (g.STAGE, g.PREVIOUS, g.WEB)]
            g.POLICY, g.KEYS = root / "policy", root / "keys"
            g.POLICY.write_bytes(b"policy")
            g.POLICY.chmod(0o600)
            keys = {name: base64.b64encode(bytes([i])*32).decode() for i, name in enumerate(["A", "B", "C", "Mac"])}
            g.KEYS.write_text(json.dumps(keys))
            g.GRAPH = root / "graph"
            g.GRAPH.mkdir()
            work = root / ("inventory-26" if g.CURRENT_CATALOG else "inventory-21")
            work.mkdir()
            original = [work / "services.sqlite", work / "schedule.json", g.GRAPH / "project.json"]
            for file in original:
                file.write_text(file.name)
            g.PREVIOUS.mkdir()
            (g.PREVIOUS / g.SERVICE).write_text("web21 unit")
            (g.PREVIOUS / "enrollment.json").write_text("original enrollment")
            (g.STAGE / "public/static").mkdir(parents=True)
            for name in ("index.html", "style.css", "cognition.html", "static/scene.js", "static/app.js",
                         "static/cognition.js", "static/cognition.css"):
                (g.STAGE / "public" / name).write_text(name)
            if g.NAVIGATION:
                (g.STAGE / "public/static/terrain.bin").write_bytes(b"terrain")
            for name in ("clusterpilot-web", "clusterpilot-cognition", "clusterpilot-services"):
                (g.STAGE / name).write_text("new package")
            with patch.object(g, "run") as run, patch.object(g, "check_inventory_upgrade") as guard, \
                    patch.object(g, "live_catalog", return_value="ok"), patch.object(g, "catalogs", return_value=["", "ok"]), \
                    patch.object(g, "check_projection"), patch.object(g, "check_status"), patch.object(g.subprocess, "run"):
                g.prepare()
                guard.assert_called_once()
                prior = "20261224-r22-groups" if g.NAVIGATION else "20261223-r21-inventory"
                if g.PREVIEW or g.SPLIT:
                    prior = "20261224-r24-navigation"
                if g.PATHS:
                    prior = "20261224-r26-catalog"
                if g.ADMIN:
                    prior = "20261226-r27-paths"
                if g.PROFILES:
                    prior = "20261229-r28-admin"
                self.assertEqual(run.call_args_list[0].kwargs["cwd"], root / prior)
            self.assertEqual((g.WEB / "inventory.ready").is_file(), g.CURRENT_CATALOG)
            self.assertEqual((g.WEB / "public/static/terrain.bin").exists(), g.NAVIGATION)
            self.assertEqual((g.WEB / "enrollment.json").read_text(), "original enrollment")
            self.assertEqual((g.WEB / "clusterpilot-services").read_text(), "new package")
            self.assertEqual((g.WEB / g.SERVICE).read_text(), "web21 unit")
            for file in original:
                self.assertEqual(file.read_text(), file.name)

    def test_admin_override_only_applies_to_ui_and_rolls_back_its_own_files(self):
        g = self.load("20261229-r28-admin")
        mounts = (SCRIPT.parent / "web-admin.conf").read_text().splitlines()[1:]
        self.assertEqual(len(mounts), 4)
        for line in mounts:
            self.assertTrue(line.startswith(f"BindReadOnlyPaths={g.STAGE}/"))
        with tempfile.TemporaryDirectory() as root, patch.object(g, "run") as run:
            g.STAGE = SCRIPT.parent
            g.ADMIN_CONF = Path(root) / "95-clusterpilot-web28.conf"
            g.admin_ui(True)
            expected = g.ADMIN_CONF.read_bytes()
            with self.assertRaises(FileExistsError):
                g.admin_ui(True)
            g.ADMIN_CONF.write_bytes(b"other deployment")
            with self.assertRaisesRegex(RuntimeError, "override changed"):
                g.admin_ui(False)
            g.ADMIN_CONF.write_bytes(expected)
            g.admin_ui(False)
            g.admin_ui(False)
            self.assertFalse(g.ADMIN_CONF.exists())
            self.assertEqual(run.call_args_list, [
                call("systemctl", "daemon-reload"), call("systemctl", "restart", g.UI),
                call("systemctl", "is-active", g.UI)] * 2)

    def test_paths_require_a_confirmed_catalog_and_identical_programs(self):
        g = self.load("20261226-r27-paths")
        with patch.object(g, "PREVIOUS") as previous, patch.object(g, "POLICY") as policy, patch.object(g, "run") as run:
            policy.parent = g.RELEASES
            policy.stat.return_value.st_uid = 1234
            files = {}
            for name in ("enrollment.json", "inventory.ready"):
                file = unittest.mock.MagicMock(spec=Path)
                file.is_symlink.return_value = False
                meta = file.stat.return_value
                meta.st_uid, meta.st_nlink, meta.st_mode, meta.st_size = 0, 1, 0o644, 0
                files[name] = file
            previous.__truediv__.side_effect = lambda name: files.get(name, g.RELEASES / name)
            with patch.object(Path, "is_file", return_value=True), patch.object(Path, "is_symlink", return_value=False), \
                    patch.object(Path, "stat") as stat:
                stat.return_value.st_nlink, stat.return_value.st_uid, stat.return_value.st_mode = 1, 1234, 0o600
                files["inventory.ready"].is_file.return_value = False
                with self.assertRaisesRegex(RuntimeError, "not confirmed"):
                    g.check_inventory_upgrade()
                files["inventory.ready"].is_file.return_value = True
                g.check_inventory_upgrade()
                for name in ("clusterpilot-web", "clusterpilot-cognition", "clusterpilot-services",
                             "public/static/terrain.bin", "public/static/scene.js"):
                    run.assert_any_call("cmp", g.STAGE / name, g.RELEASES / name)

    def test_catalog_rollback_restarts_stopped_gateway_and_respects_new_writes(self):
        g = self.load("20261224-r26-catalog")
        with tempfile.TemporaryDirectory() as root:
            base = Path(root).resolve()
            g.WEB, g.PREVIOUS, g.CURRENT = base/"site", base/"old", base/"current"
            g.WEB.mkdir()
            g.PREVIOUS.mkdir()
            g.CURRENT.symlink_to(g.PREVIOUS)
            with patch.object(g.os, "geteuid", return_value=0), patch.object(g, "run") as run, \
                    patch.object(g, "switch") as switch, patch.object(g, "STAGE") as stage:
                stage.stat.return_value.st_uid, stage.stat.return_value.st_mode = 0, 0o700
                stage.__eq__.return_value = True
                g.main("rollback")
                run.assert_called_once_with("systemctl", "start", g.SERVICE)
                g.CURRENT.unlink()
                g.CURRENT.symlink_to(g.WEB)
                g.main("rollback")
                switch.assert_called_once_with(g.PREVIOUS)
                (g.WEB / "inventory.ready").touch()
                with self.assertRaisesRegex(RuntimeError, "reconcile"):
                    g.main("rollback")
                switch.assert_called_once()

    def test_gateway_must_read_the_site_as_the_service_user(self):
        g = self.load("20261224-r24-navigation")
        with patch.object(g, "POLICY") as policy, patch.object(g.subprocess, "run") as run:
            identity = policy.stat.return_value
            identity.st_uid = identity.st_gid = 0
            with self.assertRaises(RuntimeError):
                g.check_gateway_access()
            run.assert_not_called()
            identity.st_uid = identity.st_gid = 12345
            run.side_effect = g.subprocess.CalledProcessError(1, "sha256sum")
            with self.assertRaises(g.subprocess.CalledProcessError):
                g.check_gateway_access()
            run.assert_called_once_with(["sha256sum", "--strict", "--quiet", "-c", g.WEB / "SHA256SUMS"],
                                        cwd=g.WEB, user=12345, group=12345, extra_groups=[],
                                        capture_output=True, timeout=45, check=True)

    def test_report_wait_cannot_disable_the_total_deadline(self):
        for folder in ("20261223-r19-spaces3", "20261224-r23-groups2"):
            with self.subTest(folder):
                self.check_report_wait(self.load(folder))

    def check_report_wait(self, g):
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
        for folder in ("20261223-r19-spaces3", "20261224-r23-groups2"):
            with self.subTest(folder):
                self.check_confirmation(self.load(folder))

    def check_confirmation(self, g):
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
