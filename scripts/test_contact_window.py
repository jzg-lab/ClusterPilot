"""Synthetic readings only. The test never opens a member connection."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "deploy/peer"))
try:
    from contact_window import measure
finally:
    sys.path.pop(0)


class ContactWindowTests(unittest.TestCase):
    good = dict(configured=True, original_up=1, relay_seen=True, transport_up=True)

    def run_window(self, rows, role="C"):
        now = [0]
        queue = iter(rows)

        def pause(n):
            now[0] += n

        def observe():
            value = next(queue)
            if value == "slow":
                pause(15)
                return self.good
            if value == "unknown":
                raise RuntimeError("missing observation")
            return {**self.good, **value}

        return measure(role, observe, len(rows), 5, lambda: now[0], pause)

    def test_temporary_loss_survives_recovery(self):
        result = self.run_window([{}, dict(transport_up=False), {}, {}])
        self.assertFalse(result["continuous"])
        self.assertEqual(result["counts"], {"primaryObserved": 4, "observed": 3, "disconnected": 1})
        self.assertEqual([r["offsetMs"] for r in result["transitions"]], [0, 5000, 10000])

    def test_disagreement_and_missing_samples(self):
        states = [dict(relay_seen=False), "unknown", dict(configured=False), {}]
        result = self.run_window(states)
        self.assertFalse(result["continuous"])
        self.assertEqual([r["D"] for r in result["transitions"]],
                         ["unconfirmed", "unknown", "missing", "observed"])

    def test_primary_alone_and_long_gap(self):
        self.assertFalse(self.run_window([{}, "slow", {}])["continuous"])
        self.assertFalse(self.run_window([{}, dict(original_up=0), {}])["continuous"])
        self.assertTrue(self.run_window([dict(original_up=0)] * 3, "B")["continuous"])
        self.assertTrue(self.run_window([{}] * 3)["continuous"])

    def test_existing_physical_contact_counts_once(self):
        observation = dict(transport_up=False, original_up=0, physical_B=True, physical_D=True)
        self.assertTrue(self.run_window([observation] * 3, "Mac")["continuous"])
        self.assertFalse(self.run_window([{**observation, "relay_seen": False}] * 3, "Mac")["continuous"])
