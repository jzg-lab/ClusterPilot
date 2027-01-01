import json
import unittest
from sync_peer_receipts import sync


class SyncTest(unittest.TestCase):
    def test_offline_exporter_does_not_block_other_end(self):
        imported = []
        published = []
        rid = "5" * 32

        def call(role, cmd, payload):
            if role == "B":
                raise RuntimeError("unavailable")
            if role == "C":
                return json.dumps(dict(role="target", source="B", node="C", action="hostname", version=3,
                                       result="ok", request_id=rid, agent="observer", hostname="private",
                                       sample_digest="a" * 64)).encode() + b"\n"
            self.assertEqual(role, "A")
            if "--role" in cmd:
                self.assertIn("--role target", cmd)
                self.assertNotIn(b"private", payload)
                imported.append(json.loads(payload))
            elif "--ledger" in cmd:
                return json.dumps(dict(state="source_missing", request_id=rid)).encode() + b"\n"
            else:
                self.assertIn("current_receipts.py publish", cmd)
                self.assertIn("20261224-web26-catalog) cd /opt/clusterpilot-releases/20261224-r26-catalog", cmd)
                self.assertIn("20261226-web27-paths) cd /opt/clusterpilot-releases/20261226-r27-paths", cmd)
                self.assertIn("20261229-web28-admin) cd /opt/clusterpilot-releases/20261229-r28-admin", cmd)
                self.assertIn("20270101-web29-profiles) cd /opt/clusterpilot-releases/20270101-r29-profiles", cmd)
                published.append(True)
            return b""

        result, _ = sync(call)
        self.assertEqual(result["unavailable"], ["B"])
        self.assertEqual(result["states"], {"source_missing": 1})
        self.assertEqual(len(imported), 1)
        self.assertEqual(published, [True])

    def test_wrong_subject_or_incomplete_data_never_reaches_a(self):
        for row in (b"{}", b'{"role":"target"}' + b"\n",
                    json.dumps(dict(role="source", source="B", node="C", action="hostname",
                                    result="forbidden", request_id="0" * 32, agent="other")).encode() + b"\n"):
            def call(role, cmd, payload):
                self.assertEqual(role, "B")
                return row
            with self.assertRaises(RuntimeError):
                sync(call, ["B"])
