"""Delivery decisions when the contact disappears while observing P7."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tests"))
try:
    from retained_path import BeforeRequest, confirmed_read
finally:
    sys.path.pop(0)


class ConfirmedPathTest(unittest.TestCase):
    def setUp(self):
        self.now = 0
        self.sent = []

    def wait(self, delay):
        self.now += delay

    def read(self):
        self.sent.append(self.now)
        return "receipt"

    def exercise(self, route, read=None, until=10):
        observations = iter(route)
        return confirmed_read("case", lambda: next(observations, False), read or self.read, until,
                              clock=lambda: self.now, pause=self.wait, report=lambda *args: None)

    def test_recover_before_sending(self):
        self.assertEqual(self.exercise([True, False, True, True, True]), "receipt")
        self.assertEqual(self.sent, [3])

    def test_failure_before_request_rechecks_both_sides(self):
        def try_read():
            if self.now == 1:
                raise BeforeRequest()
            return self.read()

        self.assertEqual(self.exercise([True] * 5, try_read), "receipt")
        self.assertEqual(self.sent, [3])

    def test_no_delivery_when_unstable(self):
        with self.assertRaises(TimeoutError):
            self.exercise([False, True] * 10)
        self.assertEqual(self.sent, [])

    def test_path_changed_after_read_is_not_retried(self):
        with self.assertRaises(RuntimeError):
            self.exercise([True, True, False, True, True, True])
        self.assertEqual(self.sent, [1])

    def test_timeout_after_sending_is_not_retried(self):
        def lost():
            self.read()
            raise TimeoutError("reply lost")

        with self.assertRaisesRegex(TimeoutError, "reply lost"):
            self.exercise([True] * 10, lost)
        self.assertEqual(self.sent, [1])

    def test_late_reply_is_not_accepted(self):
        def late():
            self.wait(9)
            return self.read()

        with self.assertRaises(RuntimeError):
            self.exercise([True] * 3, late)
        self.assertEqual(len(self.sent), 1)
