"""Synthetic journal metadata. No OS journal or clock changes involved."""
import io
import json
import unittest
from unittest.mock import patch

from clock_report import main, summarize


def event(wall, mono, boot="unprinted-boot"):
    return json.dumps({"__REALTIME_TIMESTAMP": str(wall), "__MONOTONIC_TIMESTAMP": str(mono),
                       "_BOOT_ID": boot, "MESSAGE": "unprinted-body"})


class ClockReportTest(unittest.TestCase):
    def test_long_quiet_gap_is_not_a_jump(self):
        report = summarize([event(0, 0), event(600_000_004, 600_000_000)])
        self.assertEqual(report["max_monotonic_gap_us"], 600_000_000)
        self.assertEqual(report["largest_difference"]["difference_us"], 4)
        self.assertEqual(report["jumps"], 0)
        self.assertNotIn("unprinted", json.dumps(report))

    def test_forward_and_backward(self):
        report = summarize([event(1, 0), event(2_000_002, 1), event(0, 3)])
        self.assertEqual(report["jumps"], 2)
        self.assertEqual(report["largest_difference"]["difference_us"], -2_000_004)
        self.assertEqual(report["largest_difference"]["before"], "1970-01-01T00:00:02.000002Z")

    def test_do_not_compare_reboots_or_reordered_entries(self):
        report = summarize([event(1, 1), event(10_000_000, 2, "other"),
                            event(0, 0, "other"), event(1, 1, "other")])
        self.assertEqual(report["boot_changes"], 1)
        self.assertEqual(report["out_of_order"], 1)
        self.assertEqual(report["pairs"], 1)
        self.assertEqual(report["jumps"], 0)

    def test_incomplete_input_does_not_emit_partial_report(self):
        for data in ["", event(1, 2), event(1, 2) + "\n" + event(2, 3) + "\nunprinted",
                     event(1, 2) + "\n" + event(-1, 4), "{}"]:
            with self.subTest(data=data), patch("sys.stdin", io.StringIO(data)), \
                    patch("sys.stdout", io.StringIO()) as out, patch("sys.stderr", io.StringIO()) as err:
                self.assertEqual(main(), 2)
                self.assertEqual(out.getvalue(), "")
                self.assertNotIn("unprinted", err.getvalue())
