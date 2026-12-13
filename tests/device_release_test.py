"""Check the real renewal command and pure deployment transforms without systemd or keys from a host."""
import base64
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "deploy" / "peer"))
import device_release as release
import device_publish as publish


class ReleaseTest(unittest.TestCase):
    def test_scoped_upgrade_and_recovery(self):
        key = base64.b64encode(os.urandom(32)).decode()
        old = dict(read_windows=[release.SCOPE], nodes=dict(B={}, C={}, Mac={}))
        a = release.configs("A", old)[release.NEXT]
        self.assertEqual(a["read_windows"], [dict(release.SCOPE, version=3)])
        self.assertEqual(old["read_windows"][0]["version"], 2)
        self.assertEqual(a["device_roster"]["recipients"], ["C", "B"])
        with self.assertRaises(RuntimeError):
            release.configs("A", dict(old, read_windows=[]))
        admin = dict(source="A", agent="controller", read_hostname=True, read_resources=True)
        for role in ("B", "C"):
            node = dict(node=role, callers=[admin], listen="10.99.0.2:7411",
                        audit_file=f"/var/lib/{release.NODES[role][0]}/audit.jsonl",
                        version=1 if role == "B" else 2)
            src = dict(source="B", agents=dict(observer=dict(nodes=["C"], resource_nodes=["C"])),
                       nodes=dict(C=dict(endpoint="https://c.invalid:7411", private_ip="10.99.0.3",
                                         agent_token_files=dict(observer="service"), ca_file="cert")))
            if role == "C":
                node["callers"].append(dict(source="B", agent="observer", token_file="service",
                                            read_window_key="pin", require_deadline=True,
                                            read_hostname=True, read_resources=True))
            plan = release.configs(role, node, key, src)
            self.assertEqual(plan[release.RECOVERY], dict(node, version=node["version"] + 2, callers=[admin]))
            self.assertEqual(plan[release.NEXT]["callers"], node["callers"])
            if role == "C":
                self.assertTrue(plan[release.NEXT]["device_reads"]["shared"])
                node["callers"][1]["require_deadline"] = False
            else:
                self.assertEqual(plan[release.NEXT]["device_client"]["remote"], "10.99.0.3:7411")
                self.assertEqual(plan[release.SOURCE]["nodes"]["C"],
                                 dict(src["nodes"]["C"], endpoint=f"https://c.invalid:{release.PORT}",
                                      private_ip="127.0.0.1"))
                src["nodes"]["C"]["private_ip"] = "127.0.0.1"
            with self.assertRaises(RuntimeError):
                release.configs(role, node, key, src)

    def test_renew_and_retire(self):
        binary = os.environ["CP_DEVICE"]
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            auth = root / "authority"
            feed = root / "feed"
            feed.mkdir()
            group = feed.stat().st_gid

            def execute(*args):
                subprocess.run([binary, *args], check=True, capture_output=True, timeout=5)

            execute("authority", auth, "trial")
            now = int(time.time()) - 1000
            devices = []
            for name in ("B", "C"):
                execute("enroll", root / name, "trial", name, auth / "public.key")
                devices.append(dict(id=name, public=(root / name / "public.key").read_text(),
                                    expires_unix=now + 999999))
            plan = dict(network="trial", version=1, issued_unix=now, expires_unix=now + 604800,
                        devices=devices, routes=[release.ROUTE])
            (root / "plan").write_text(json.dumps(plan))
            execute("sign", auth, root / "plan")
            status = publish.renew(root, feed, binary, group)
            self.assertEqual(status["version"], 2)
            file = feed / publish.ROSTER
            self.assertEqual(list(feed.iterdir()), [file])
            self.assertEqual(file.stat().st_mode & 0o777, 0o640)
            self.assertEqual(json.loads(file.read_bytes())["body"]["roster"]["devices"], devices)
            self.assertEqual(publish.renew(root, feed, binary, group), status)
            for name in ("B", "C"):
                execute("apply", root / name, file)
            with self.assertRaises(subprocess.CalledProcessError):
                publish.renew(root, feed, binary, group, ["B", "1"])
            status = publish.renew(root, feed, binary, group, ["B", "2"])
            self.assertEqual((status["version"], status["devices"], status["routes"]), (3, 1, 0))
            before = file.read_bytes()
            self.assertEqual(publish.renew(root, feed, binary, group), status)
            self.assertEqual(before, file.read_bytes())
            self.assertEqual(json.loads(before)["body"]["retired"], [devices[0]["public"]])
            execute("apply", root / "C", file)
            file.unlink()
            file.symlink_to(auth / publish.ROSTER)
            with self.assertRaises(ValueError):
                publish.renew(root, feed, binary, group)


if __name__ == "__main__":
    unittest.main()
