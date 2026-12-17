"""Check the packaged service contract without installing or running a unit."""
from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tests"))
try:
    from rust_packages import verify_service, verify_timer
finally:
    sys.path.pop(0)


class ServiceContractTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.stage = Path(tmp.name)

    def test_controller_checks_role_and_full_command(self):
        path = self.stage / "clusterpilot-controller.service"
        original = (ROOT / "deploy/peer" / path.name).read_text()
        entries = {self.stage / "clusterpilot"}
        path.write_text(original)
        verify_service(path, entries)
        for before, after in [
            ("User=cp-controller", "User=root"),
            ("Group=cp-controller", "Group=cp-executor"),
            ("/opt/clusterpilot/bin/clusterpilot ", "/opt/previous/bin/clusterpilot "),
            (" controller ", " executor "),
            ("ExecStart=", "ExecStartPre=/bin/false\nExecStart="),
        ]:
            with self.subTest(after=after):
                self.assertIn(before, original)
                path.write_text(original.replace(before, after))
                with self.assertRaises(ValueError):
                    verify_service(path, entries)

    def test_dynamic_account_and_missing_binary(self):
        path = self.stage / "clusterpilot-web.service"
        original = (ROOT / "deploy/web" / path.name).read_text()
        entries = {self.stage / "clusterpilot-web"}
        path.write_text(original)
        verify_service(path, entries)
        with self.assertRaises(ValueError):
            verify_service(path, set())
        path.write_text(original.replace("DynamicUser=yes", "DynamicUser=no"))
        with self.assertRaises(ValueError):
            verify_service(path, entries)

    def test_timer_cannot_reschedule_or_change_service(self):
        path = self.stage / "clusterpilot-peers.timer"
        original = (ROOT / "ui" / path.name).read_text()
        services = {path.with_suffix(".service")}
        path.write_text(original)
        verify_timer(path, services)
        with self.assertRaises(ValueError):
            verify_timer(path, set())
        for setting in ["Unit=clusterpilot-web.service", "OnBootSec=0", "OnCalendar=hourly"]:
            with self.subTest(setting=setting):
                path.write_text(original.replace("[Timer]", "[Timer]\n"+setting))
                with self.assertRaises(ValueError):
                    verify_timer(path, services)
