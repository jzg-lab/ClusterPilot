import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from peer_report import compare, merge, normalize


class ReportTest(unittest.TestCase):
    def rows(self, left, right):
        with TemporaryDirectory() as root:
            paths = [Path(root)/name for name in ("b", "c")]
            for path, rows in zip(paths, (left, right)):
                path.write_text("".join(json.dumps(row)+"\n" for row in rows)+"{\"uncommitted\":")
            return list(compare("B", "C", *paths))

    def test_duplicate_missing_and_outcomes(self):
        success = dict(source="B", node="C", agent="build", action="hostname", result="ok",
                       hostname="test-node", sampled_at="2026-12-12T15:10:00.012300Z")
        one = dict(success, request_id="a"*32)
        two = dict(success, request_id="b"*32, result="unreachable")
        three = dict(success, request_id="c"*32, result="forbidden")
        four = dict(success, request_id="d"*32)
        unmatched = dict(success, source="A", request_id="f"*32)
        rows = self.rows([one, one, two, three, four, unmatched],
                         [dict(one, sampled_at="2026-12-12T15:10:00.0123Z"),
                          dict(two, result="ok"), dict(four, agent="other")])
        self.assertEqual([row["state"] for row in rows],
                         ["matching_sample", "different_outcomes", "target_missing", "identity_mismatch"])
        self.assertNotIn("test-node", json.dumps(rows))

    def test_different_receipts_never_overwrite_one_another(self):
        row = dict(source="B", node="C", agent="build", action="hostname", result="forbidden", request_id="a"*32)
        self.assertEqual(self.rows([row, row], [row])[0]["state"], "matching_refusal")
        self.assertEqual(self.rows([], [row])[0]["state"], "source_missing")
        self.assertEqual(self.rows([row, dict(row, result="uncertain")], [row])[0]["state"], "conflicting_records")

    def test_merge_survives_reopen_import_order_and_duplication(self):
        c = dict(os="linux", arch="x86_64", cpu_threads=4, memory_total_bytes=200, memory_available_bytes=50,
                 disk_total_bytes=120, disk_available_bytes=33)
        event = dict(source="B", node="C", agent="observer", action="resources", request_id="3"*32,
                     resources=c, sampled_at="2026-12-13T03:04:05.00123Z", result="ok")
        src = normalize(event, "B", "C", "source")
        dst = normalize(dict(event, version=7), "B", "C", "target")
        self.assertNotIn("disk_total_bytes", json.dumps(src))
        with self.assertRaises(ValueError):
            normalize(dst, "B", "C", "source", exported=True)
        with TemporaryDirectory() as root:
            path = Path(root) / "receipts.sqlite3"
            def commit(*records):
                return merge(path, "B", "C", records)
            self.assertEqual(commit(dst)[0]["state"], "source_missing")
            self.assertEqual(commit(src, dst)[0]["state"], "matching_sample")
            self.assertEqual(commit(src, src, dst, dst), commit())
            self.assertEqual(commit()[0]["target_version"], 7)
            self.assertEqual(len(commit()), 1)
            self.assertEqual(commit(dict(dst, version=8))[0]["state"], "conflicting_records")
            self.assertEqual(commit(src, dst)[0]["state"], "conflicting_records")
            self.assertEqual(merge(path, "C", "B", []), [])
        self.assertEqual(self.rows([event], [dict(event, resources=dict(c, cpu_threads=8))])[0]["state"], "sample_mismatch")
        self.assertEqual(self.rows([event], [dict(event, action="hostname", hostname="sample")])[0]["state"], "identity_mismatch")

    def test_late_delivery_and_lost_response_are_not_success(self):
        b = dict(source="B", node="C", agent="observer", action="hostname",
                 result="unreachable", request_id="8"*32)
        c = dict(b, result="request_expired")
        self.assertEqual(self.rows([b],[c])[0]["state"],"expired_at_target")
        self.assertEqual(self.rows([b],[])[0]["state"],"target_missing")
        self.assertEqual(self.rows([c],[c])[0]["state"],"matching_refusal")
        late = dict(b,result="ok",hostname="example",sampled_at="2026-12-13T05:01:00Z")
        row=self.rows([b],[late])[0]
        self.assertEqual(row["state"],"sample_not_received")
        self.assertIsNone(row["sampled_at"])
        self.assertEqual(self.rows([b],[late,c])[0]["state"],"conflicting_records")
        self.assertEqual(self.rows([b],[dict(c,hostname="unexpected")])[0]["state"],"different_outcomes")

    def test_unconfirmed_refusal_stays_a_mismatch(self):
        source = dict(source="B", node="C", agent="observer", action="resources", result="unreachable",
                      request_id="a"*32, at="2026-12-13T22:03:37.949952Z")
        for refusal in ("read_window_missing", "read_window_withdrawn", "forbidden"):
            target = dict(source, result=refusal, at="2026-12-13T22:03:29.962465Z")
            row = self.rows([source], [target])[0]
            self.assertEqual(row["state"], "different_outcomes")
            self.assertEqual(row["detail"], "refusal_not_received")
            self.assertEqual(row["source_result"], "unreachable")
            self.assertEqual(row["target_result"], refusal)
            self.assertEqual(row["target_recorded_at"], "2026-12-13T22:03:29.962465000Z")
            self.assertIsNone(row["sampled_at"])
            for records in ([], [dict(target, agent="other")], [dict(target, sampled_at=target["at"])],
                            [target, dict(target, result="ok")]):
                self.assertNotIn("detail", self.rows([source], records)[0])
