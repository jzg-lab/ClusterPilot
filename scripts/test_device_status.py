import datetime
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "deploy" / "peer"))
import device_status as status


class StatusTest(unittest.TestCase):
    def setUp(self):
        self.now = 1700000000
        self.plan = dict(read_windows=[status.SCOPE], device_roster=dict(file=str(status.ROSTER), recipients=["C", "B"]))
        self.raw = json.dumps(dict(body=dict(roster=dict(network="clusterpilot-server-reads-v1", version=7,
                              issued_unix=self.now-2, expires_unix=self.now+100, routes=[status.ROUTE],
                              devices=[dict(id=k, public="no-export", expires_unix=self.now+60) for k in "BC"])))).encode()
        stamp = datetime.datetime.fromtimestamp(self.now, datetime.timezone.utc).isoformat()
        e = dict(source="A", agent="controller", result="ok", at=stamp)
        self.history = [dict(e, node=k, action="device_roster", request_id=k.lower()*32,
                             device_roster=dict(node=k, version=7, expires_unix=self.now+100,
                                                sha256=hashlib.sha256(self.raw).hexdigest())) for k in "BC"]
        self.history.append(dict(e, node="C", action="read_window", request_id="a"*32, read_window=dict(
            scope=status.SCOPE, result="ok", confirmed_id="a"*32, attempt_id="a"*32, confirmed_unix=self.now-2,
            read_until_unix=self.now-2+604800)))

    def snapshot(self):
        events = b"".join(json.dumps(row).encode()+b"\n" for row in self.history)
        return status.snapshot(self.raw, events + b"{", self.plan, self.now)

    def test_confirms_only_current_decision(self):
        out = self.snapshot()
        self.assertEqual(out["deviceUntilMs"], (self.now+60)*1000)
        self.assertTrue(out["windowConfirmed"] and all(r["confirmed"] for r in out["recipients"]))
        self.assertNotIn("no-export", json.dumps(out))
        self.assertNotIn("a"*32, json.dumps(out))
        self.history[0]["device_roster"]["sha256"] = "b"*64
        self.assertFalse(self.snapshot()["recipients"][0]["confirmed"])
        self.history.append(dict(self.history[1], result="unconfirmed"))
        self.assertFalse(self.snapshot()["recipients"][1]["confirmed"])
        self.plan["read_windows"] = [dict(status.SCOPE, withdraw=True)]
        self.assertFalse(self.snapshot()["windowConfirmed"])
        self.history[2]["read_window"].update(withdraw=True, read_until_unix=0)
        self.assertTrue(self.snapshot()["windowConfirmed"])
        self.history[2]["read_window"]["attempt_id"] = "d"*32
        self.assertFalse(self.snapshot()["windowConfirmed"])

    def test_reject_unapproved_and_bound_ledger(self):
        self.plan["read_windows"] = []
        with self.assertRaises(ValueError):
            self.snapshot()
        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / "log"
            file.write_bytes(b"ignored\n" + b"x"*80 + b"\nlast\n")
            self.assertEqual(status.read_file(file, 64, True), b"last\n")
            with self.assertRaises(ValueError):
                status.read_file(file, 64)
