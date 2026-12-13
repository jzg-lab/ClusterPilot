import json
from pathlib import Path
import tempfile
import unittest

from peer_history import SCOPE, LIMIT, load_history, project


class PeerHistoryTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name) / "history.json"
        self.event = dict(
            SCOPE,
            action="hostname",
            state="matching_sample",
            request_id="0" * 32,
            target_version=1,
            recorded_at="2026-12-12T15:00:00.123456789Z",
            sampled_at="2026-12-12T15:00:00.010000000Z",
            sample_digest="excluded",
            hostname="excluded",
            resources={"private": "excluded"},
        )

    def read(self, snapshot, members=("B", "C")):
        self.path.write_text(json.dumps(snapshot))
        return load_history([{"id": n} for n in members], self.path)

    def test_public_fields_and_source_scope(self):
        snapshot = project([self.event, dict(self.event, agent="other"), dict(self.event, source="A")])
        self.assertNotIn("excluded", json.dumps(snapshot))
        self.assertEqual(len(snapshot["rows"]), 1)
        self.assertEqual(self.read(snapshot), snapshot)
        self.assertIsNone(self.read(snapshot, ("B",)))
        self.assertIsNone(self.read(dict(snapshot, source="A")))
        self.assertIsNone(self.read(dict(snapshot, agent="other")))
        self.assertNotIn("private", json.dumps(self.read(dict(snapshot, unexpected="private"))))
        self.assertEqual(self.read(dict(snapshot, rows=[self.event])), snapshot)

    def test_malformed_and_oversized_history_is_unavailable(self):
        snapshot = project([self.event])
        for k, v in [
            ("state", "unknown"),
            ("sampled_at", None),
            ("request_id", "error"),
            ("target_version", True),
            ("recorded_at", "2026-13-13T00:00:00.020000000Z"),
        ]:
            self.assertIsNone(self.read(dict(snapshot, rows=[dict(self.event, **{k: v})])))
        self.assertIsNone(self.read(dict(snapshot, rows=[self.event] * 2)))
        self.assertIsNone(self.read(dict(snapshot, extra="0" * 65536)))
        self.assertIsNone(self.read(project([])))
        self.assertIsNone(self.read(dict(snapshot, generated_at=2**60)))

    def test_missing_side_and_bounded_sort(self):
        events = [
            dict(
                self.event,
                request_id=format(n, "032x"),
                state="target_missing",
                sampled_at=None,
                target_version=None,
            )
            for n in range(60)
        ]
        rows = self.read(project(events))["rows"]
        self.assertEqual(len(rows), LIMIT)
        self.assertEqual(rows[0]["request_id"], events[-1]["request_id"])
        self.assertIsNone(rows[0]["target_version"])
