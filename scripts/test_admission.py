"""Offline safety checks for public membership export, attestation and expiry."""
import base64
import copy
import json
from pathlib import Path
import sys
import tempfile
from unittest import TestCase
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "deploy" / "peer"))
try:
    import admission_source as source
    import admission_monitor as monitor
finally:
    sys.path.pop(0)


def inputs():
    data, active = {}, []
    for index, name in enumerate(("Mac", "C"), start=1):
        row = dict(source.RESTRICTIONS, expiry_unix=300000)
        active.append(dict(row, credential_id=name))
        data[name] = dict(row, created_at_unix=8,
                          pubkey=base64.b64encode(bytes([index])*32).decode(), secret="omit-me")
    return data, dict(credentials=active)


class Source(TestCase):
    def test_only_public(self):
        data, live = inputs()
        public = source.project(data, live, 100)
        self.assertEqual([x["id"] for x in public], ["C", "Mac"])
        for row in public:
            self.assertEqual(set(row), {"id", "pubkey", "created_at_unix", "expiry_unix"})
        self.assertNotIn("omit-me", str(public))
        live["credentials"].reverse()
        data["Mac"]["secret"] = "rotated"
        self.assertEqual(source.commitment(public), source.commitment(source.project(data, live, 121)))
        data["C"]["pubkey"] = base64.b64encode(bytes([9])*32).decode()
        self.assertNotEqual(source.commitment(public), source.commitment(source.project(data, live, 121)))

    def test_reject(self):
        for k, v in [("allow_relay", True), ("allowed_proxy_cidrs", ["x"]), ("groups", ["a"]),
                     ("reusable", True), ("extra", False), ("pubkey", "x"),
                     ("created_at_unix", 101), ("expiry_unix", 100), ("allow_relay", 0)]:
            data, live = inputs()
            data["C"][k] = v
            with self.assertRaises(ValueError):
                source.project(data, live, 100)
        for k, v in [("reusable", True), ("expiry_unix", 222), ("groups", ["x"]), ("extra", True)]:
            data, live = inputs()
            live["credentials"][0][k] = v
            with self.assertRaises(ValueError):
                source.project(data, live, 100)
        data, live = inputs()
        live["credentials"].pop()
        with self.assertRaises(ValueError):
            source.project(data, live, 100)
        with self.assertRaises(ValueError):
            json.loads('{"C":1,"C":1}', object_pairs_hook=source.unique)

    def test_decisions(self):
        data, live = inputs()
        policy = dict(members=source.project(data, live, 100), issued_unix=100, expires_unix=180000)
        def choose(confirmation, now=100000, blocked=False):
            return monitor.choose(policy, "same", confirmation, now, blocked)

        self.assertEqual(choose(("same", 100000)), "renew")
        self.assertEqual(choose(("same", 99970)), "retain")
        self.assertEqual(choose(("same", 100001)), "retain")
        self.assertEqual(choose(("same", 150), now=150), "retain")
        self.assertEqual(choose(None), "retain")
        self.assertEqual(choose(None, now=99), "blocked")
        self.assertEqual(choose(("other", 100000)), "blocked")
        self.assertEqual(choose(("unconfirmed", 100000)), "blocked")
        self.assertEqual(choose(("same", 180000), now=180000), "expired")
        self.assertEqual(choose(("same", 100000), blocked=True), "blocked")
        policy["members"][1]["expiry_unix"] = 98
        self.assertEqual(choose(("same", 100000)), "expired")

    def test_no_web_symlink_or_unbounded_read(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "receipt"
            monitor.atomic(path, b"test")
            self.assertEqual(monitor.small(path), b"test")
            link = Path(d) / "link"
            link.symlink_to(path)
            with self.assertRaises(OSError):
                monitor.small(link)
            path.write_bytes(b"x"*8193)
            with self.assertRaises(ValueError):
                monitor.small(path)

    def test_latched_stop(self):
        data, live = inputs()
        policy = dict(version=1, network="lab", members=source.project(data, live, 100),
                      issued_unix=100, expires_unix=180000)
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "approved").write_bytes(source.canonical(policy))
            with patch.multiple(monitor, APPROVAL=root / "approved", RUN=root, STOP=root / "stop"), \
                    patch.object(monitor, "latest", return_value=(copy.deepcopy(policy), b"test")), \
                    patch.object(monitor, "run") as run, patch.object(monitor.time, "time", return_value=101), \
                    patch.object(monitor, "proof") as proof:
                proof.return_value = ("unconfirmed", 101)
                monitor.tick()
                self.assertTrue((root / "stop").exists())
                proof.return_value = (source.commitment(policy["members"]), 101)
                monitor.tick()
                self.assertEqual(run.call_count, 2)
                run.assert_called_with("systemctl", "stop", monitor.UNIT)
                self.assertEqual(json.loads((root / "status.json").read_bytes())["state"], "blocked")
