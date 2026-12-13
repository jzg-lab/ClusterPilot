import tempfile
import unittest
from pathlib import Path

from server import DEFAULT_NAMES, ConfigError, device_names


class NamesTest(unittest.TestCase):
    def test_persist_without_changing_other_devices(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            self.assertEqual(device_names(directory, {}), DEFAULT_NAMES)
            device_names(directory, {"node": "B", "name": " 香港一号 "})
            self.assertEqual(device_names(directory, {}), DEFAULT_NAMES | {"B": "香港一号"})
            for node, name in [("A", " "), ("B", "a\nb"), ("X", "新设备")]:
                with self.assertRaises(ConfigError):
                    device_names(directory, {"node": node, "name": name})
