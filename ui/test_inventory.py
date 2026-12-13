import json
import os
from pathlib import Path
import tempfile
import time
import unittest
from unittest.mock import patch

import server


class InventoryTest(unittest.TestCase):
    def test_scope_age_and_separate_sources(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            credential, peers = directory / "inventory", directory / "peer.json"
            credential.write_text("test-only")
            peers.write_text(json.dumps([
                {"ipv4": "10.40.0.2", "cost": "p2p"},
                {"ipv4": "10.40.0.3", "cost": "relay(2)"},
            ]))
            nodes = [
                {"source": "A", "id": "B", "private_ip": "10.40.0.2", "agents": []},
                {"source": "A", "id": "C", "private_ip": "10.40.0.3", "agents": ["management"]},
            ]
            with patch.multiple(server, DIRECTORY=directory, PEER_SNAPSHOT=peers, INVENTORY_TOKEN=credential):
                with patch.object(server, "controller", return_value=nodes) as controller:
                    snapshot = server.inventory()
                    controller.assert_called_with("/v1/inventory", "test-only")
                    self.assertEqual(snapshot["source"], "A")
                    self.assertIsNotNone(snapshot["observed_at"])
                    self.assertEqual([(n["link"], n["agents"]) for n in nodes],
                                     [("direct", []), ("relay", ["management"])])
                    old = time.time() - 30
                    os.utime(peers, (old, old))
                    self.assertIsNone(server.inventory()["observed_at"])
                    self.assertEqual([n["link"] for n in nodes], ["unknown", "unknown"])
                    peers.write_text('[{"ipv4":"10.40.0.2","cost":3}]')
                    self.assertIsNone(server.inventory()["observed_at"])
                    nodes[0]["source"] = "B"
                    with self.assertRaisesRegex(server.ConfigError, "观察来源"):
                        server.inventory()
