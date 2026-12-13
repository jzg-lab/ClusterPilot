"""Real Rust signer and replica, simulated B measurements and service manager.

Only writes temporary state. No network, production files or clock changes.
Run with CP_MEMBERSHIP pointing at the built clusterpilot-membership binary.
"""
import base64
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from unittest import TestCase, main
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "deploy" / "peer"))
try:
    import admission_monitor as monitor
    from admission_source import canonical, commitment
finally:
    sys.path.pop(0)


class Renewal(TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = root = Path(directory.name)
        verify = Path(os.environ["CP_MEMBERSHIP"]).resolve(strict=True)
        self.calls = []
        self.evidence = None
        run = monitor.run

        def sandbox(*args, payload=b""):
            if args[0] == "systemctl":
                self.assertIn(args[1], ("restart", "stop"))
                self.assertEqual(args[2:], (monitor.UNIT,))
                self.calls.append(args[1])
                return b""
            self.assertEqual(args[0], verify)
            return run(*args, payload=payload)

        self.contact = root / "replica"
        self.handoff = root / "current.signed"
        self.initial = root / "old.signed"
        self.links = "pending"
        env = patch.multiple(monitor, STATE=root, RUN=root, SIGNER=root / "signer",
                             APPROVAL=root / "approved.json", STOP=root / "blocked",
                             VERIFY=verify, run=sandbox, online=lambda _: self.links, proof=lambda: self.evidence)
        env.start()
        self.addCleanup(env.stop)
        now = int(time.time())
        start = now - 86460
        self.members = [dict(id=node, pubkey=base64.b64encode(os.urandom(32)).decode(),
                             created_at_unix=start - 60, expiry_unix=now + lifetime)
                        for node, lifetime in (("C", 3600), ("Mac", 900000))]
        self.digest = commitment(self.members)
        self.network = "cp-lab-renew"
        # Sign a still-valid statement with a past issue time, without changing
        # the machine's clock or weakening the Rust clock high-water mark.
        with patch.object(monitor.time, "time", return_value=start):
            self.evidence = (self.digest, start)
            monitor.initialize(self.network, dict(members=self.members, observed_unix=start))
        self.evidence = None
        self.initial.write_bytes(self.handoff.read_bytes())
        self.first = monitor.command("init", self.contact, self.network, "E",
                                     monitor.SIGNER / "public.key", self.initial)
        self.assertEqual(self.first["version"], 1)
        self.links = "running"

    def test_renew_and_restart(self):
        for evidence in (None, (self.digest, int(time.time()) - 25), (self.digest, int(time.time()) + 15)):
            self.evidence = evidence
            monitor.tick()
            self.assertEqual(self.handoff.read_bytes(), self.initial.read_bytes())
        self.assertEqual(self.calls, [])
        before = (self.contact / "members.json").read_bytes()
        stamp = int(time.time())
        self.evidence = (self.digest, stamp)
        self.links = "pending"
        monitor.tick()
        self.assertEqual(self.calls, ["restart"])
        policy, raw = monitor.latest()
        self.assertEqual(self.handoff.read_bytes(), raw)
        self.assertEqual((policy["version"], policy["issued_unix"], policy["expires_unix"]),
                         (2, stamp, stamp + 604800))
        self.assertEqual(policy["members"], self.members)
        current = monitor.command("apply", self.contact, self.handoff)
        self.assertEqual(current["version"], 2)
        with self.assertRaises(subprocess.CalledProcessError):
            monitor.command("guard", self.contact, self.first["digest"])
        self.assertEqual(monitor.command("guard", self.contact, current["digest"])["stop_unix"],
                         self.members[0]["expiry_unix"])
        active = json.loads((self.contact / "members.json").read_bytes())
        self.assertEqual(active["Mac"]["expiry_unix"], stamp + 604800)
        self.assertGreater(active["Mac"]["expiry_unix"], json.loads(before)["Mac"]["expiry_unix"])
        self.assertEqual(active["C"]["expiry_unix"], self.members[0]["expiry_unix"])
        with self.assertRaises(subprocess.CalledProcessError) as rejected:
            monitor.command("apply", self.contact, self.initial)
        self.assertIn(b"version rollback", rejected.exception.stderr)
        self.links = "running"
        # Lost handoff or a delayed delivery cannot reissue a new generation.
        self.handoff.unlink()
        monitor.tick()
        self.assertEqual(self.handoff.read_bytes(), raw)
        self.assertEqual(self.calls, ["restart"])
        self.assertEqual(monitor.command("latest", monitor.SIGNER)["version"], 2)
        self.assertEqual(monitor.command("apply", self.contact, self.handoff), current)
        self.assertEqual(json.loads((self.root / "status.json").read_bytes())["state"], "running")

    def test_changed_members_stop(self):
        self.evidence = (commitment(self.members[:1]), int(time.time()))
        monitor.tick()
        self.assertEqual(json.loads(monitor.STOP.read_bytes())["reason"], "blocked")
        self.evidence = (self.digest, int(time.time()))
        monitor.tick()
        self.assertEqual(self.calls, ["stop", "stop"])
        self.assertEqual(monitor.latest()[0]["version"], 1)

    def test_expiry_stays_blocked(self):
        expiry = self.members[0]["expiry_unix"]
        with patch.object(monitor.time, "time", return_value=expiry):
            self.evidence = (self.digest, expiry)
            monitor.tick()
        self.evidence = (self.digest, int(time.time()))
        monitor.tick()
        self.assertEqual(json.loads(monitor.STOP.read_bytes())["reason"], "expired")
        self.assertEqual(self.calls, ["stop", "stop"])
        self.assertEqual(monitor.latest()[0]["version"], 1)


if __name__ == "__main__":
    main(verbosity=2)
