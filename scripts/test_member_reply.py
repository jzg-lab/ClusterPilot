"""Keep existing and newly prepared member filters consistent."""
import ipaddress
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "deploy/peer"))
try:
    from member_reply import change
finally:
    sys.path.pop(0)


def rendered():
    source = (ROOT / "deploy/bootstrap/prepare.py").read_text()
    text = source.split('filter.nft").write_text(f"""', 1)[1].split('"""', 1)[0]
    private = ipaddress.IPv4Interface("10.222.7.3/24")
    return text.format(private=private, controller="10.222.7.1").encode()


class ReplyFlowTest(unittest.TestCase):
    def test_only_add_established_tcp_responses(self):
        new = rendered()
        lines = new.splitlines(keepends=True)
        rules = [line for line in lines if b"ct direction" in line]
        self.assertEqual(rules, [b'  iifname "cp-et0" ip saddr 10.222.7.0/24 ip daddr 10.222.7.3 '
                                 b'meta l4proto tcp ct direction reply ct state established accept\n'])
        old = new.replace(rules[0], b"")
        self.assertEqual(new, change(old, "10.222.7.3/24"))
        existing = b'  iifname "cp-et0" ip saddr 10.222.7.2 ip daddr 10.222.7.3 tcp dport 7411 accept\n'
        extra = old.replace(b'  iifname "cp-et0" drop', existing + b'  iifname "cp-et0" drop', 1)
        self.assertEqual(change(extra, "10.222.7.3/24").replace(rules[0], b""), extra)
        for bad, address in [(new, "10.222.7.3/24"), (old, "10.222.7.4/24"), (old, "10.222.7.3/8"),
                             (old.replace(b"cp-et0", b"other"), "10.222.7.3/24")]:
            with self.assertRaises(RuntimeError):
                change(bad, address)
