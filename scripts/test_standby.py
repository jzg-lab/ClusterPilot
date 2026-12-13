"""Offline checks only. No real service manager, network changes or host settings."""

from pathlib import Path
import sys
from unittest import TestCase
from unittest.mock import patch, call

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "deploy" / "peer"))
try:
    import standby_origin as origin
    import physical_origin as physical
    import physical_mac as mac_helper
    import standby_peer as peer
    import standby_relay as relay
    import standby_check as cut
finally:
    sys.path.pop(0)

# Public-unicast documentation fixtures for ipaddress.is_global. No transport
# is ever opened to these addresses in this test.
A, B, C, D, MAC, OLD = [f"20.10.12.{i}" for i in range(1, 7)]
SERVERS = {"A": A, "B": B, "C": C}


class StandbyTest(TestCase):
    def test_physical_approval_preserves_servers_and_shared_publisher(self):
        inventory = dict(**SERVERS, D=D)
        for role, clients in (("B", [A, C]), ("D", [A, A, B, C])):
            local = inventory[role]
            before, after = physical.validate(role, inventory, MAC, local, clients + [B])
            self.assertEqual(set(before), {A, B, C})
            self.assertEqual(set(after), {A, B, C, MAC})
            physical.validate(role, inventory, MAC, local, clients + [MAC], True)
            old, new = physical.validate(role, dict(inventory, previous=OLD), MAC, local, clients)
            self.assertEqual(set(old), {A, B, C, OLD})
            self.assertEqual(new, after)
            for wrong in (B, D, "127.0.0.1", "10.0.0.1", "::1"):
                with self.assertRaises(RuntimeError):
                    physical.validate(role, inventory, wrong, local, clients)
            for sessions in (clients[:-1], clients + [OLD], clients + [MAC], []):
                with self.assertRaises(RuntimeError):
                    physical.validate(role, inventory, MAC, local, sessions)
            with self.assertRaises(RuntimeError):
                physical.validate(role, inventory, MAC, local, clients, True)
            with self.assertRaises(RuntimeError):
                physical.validate(role, dict(inventory, previous=C), MAC, local, clients)

    def test_physical_only_project_listener(self):
        raw = physical.B_TEMPLATE.replace("FIXED", ", ".join([A, B, C]))
        self.assertEqual(physical.b_members(raw), [A, B, C])
        for bad in [raw + "flush ruleset", raw.replace("7411", "7412"), raw.replace(C, A),
                    raw.replace("drop", "accept"), raw.replace("11010", "21776")]:
            with self.assertRaises(RuntimeError):
                physical.b_members(bad)

    def test_mac_physical_connectors_are_separate(self):
        primary, standby = peer.expected("Mac", dict(role="Mac", primary=B, relay=D))
        rows = {next(iter(primary)): 1, standby: 1, **{s: 0 for s in peer.PHYSICAL.values()}}
        peers = [{"hostname": peer.RELAY, "cost": "p2p"}, {"hostname": "me"}]
        with (patch.object(peer, "connections", return_value=rows),
              patch.object(peer, "cli", return_value=peers) as cli):
            peer.converge("Mac", primary, standby)
            cli.assert_not_called()
            state = peer.report("Mac", primary, standby)
            self.assertTrue(state["physical_B"] and state["physical_D"] and state["relay_seen"])
            self.assertFalse(state["original_up"] or state["transport_up"])
            with self.assertRaises(RuntimeError):
                peer.converge("C", primary, standby)
            rows["tcp://127.0.0.1:27463"] = 0
            with self.assertRaises(RuntimeError):
                peer.converge("Mac", primary, standby)

    def test_physical_session_must_match_local_interface_and_registered_peer(self):
        names = "utun4: tunnel\n    inet 10.1.1.2\nen1: wifi\n    inet 10.10.0.2\n"
        rows = (f"p1\nf1\nn10.1.1.2:1111->{B}:11010\nTST=ESTABLISHED\n"
                f"f2\nn10.10.0.2:2222->{D}:21776\nTST=ESTABLISHED\n"
                f"f3\nn10.10.0.2:3333->{B}:11010\nTST=SYN_SENT\n"
                f"f4\nn10.10.0.2:4444->{B}:21776\nTST=ESTABLISHED\n")
        targets = {"B": B + ":11010", "D": D + ":21776"}
        self.assertEqual(mac_helper.physical_sessions(rows, names, targets), {"B": False, "D": True})
        both = names + "utun5: also\n    inet 10.10.0.2\n"
        self.assertEqual(mac_helper.physical_sessions(rows, both, targets), {"B": False, "D": False})

    def test_only_direct_relay_neighbors_count(self):
        for costs, valid in ((["p2p", "relay(3)"], True), (["p2p", "p2p"], False), (["relay(2)"], False)):
            peers = [{"hostname": peer.RELAY, "cost": x} for x in costs] + [{"hostname": "local"}]
            with patch.object(peer, "connections", return_value={"D": 0}), patch.object(peer, "cli", return_value=peers):
                self.assertEqual(peer.report("B", set(), "D")["relay_seen"], valid)

    def test_only_expected_network_roles(self):
        request = dict(network="trial-join", local=D, origins=dict(**SERVERS, Mac=B))
        self.assertEqual(relay.validate(request), ("trial-join", sorted(SERVERS.values()), D))
        for change in (
            dict(network="trial*"),
            dict(secret="ignored"),
            dict(local=B),
            dict(origins=SERVERS),
            dict(origins=dict(**SERVERS, Mac="127.0.0.1")),
        ):
            with self.assertRaises((RuntimeError, ValueError)):
                relay.validate({**request, **change})
        unit = relay.unit(sorted(SERVERS.values())).decode()
        self.assertIn("--no-tun", unit)
        self.assertNotIn("--credential", unit)
        self.assertIn("IPAddressDeny=any", unit)
        self.assertIn("MemoryMax=160M", unit)

    def test_mac_move_does_not_remove_shared_server(self):
        for old, new in ((B, MAC), (OLD, MAC), (OLD, B)):
            before = dict(**SERVERS, Mac=old)
            after = origin.rotation(before, new, D, [C, A, B])
            self.assertEqual(after, dict(**SERVERS, Mac=new))
            self.assertEqual(set(origin.addresses(after)), {A, B, C, new})
            self.assertEqual(before["Mac"], old)
            self.assertIn(B, origin.addresses(after))
            self.assertEqual(set(origin.addresses(before)), {A, B, C, old})

    def test_reject_unexpected_clients_and_invalid_origin(self):
        before = dict(**SERVERS, Mac=B)
        for arrived in ([A, B], [A, B, C, B], [A, B, MAC], [A, C, C], []):
            with self.assertRaises(RuntimeError):
                origin.rotation(before, MAC, D, arrived)
        for addr in (C, D, "192.168.0.1", "224.0.0.1", "example.test", "1.2.3.4/32", "::1", None):
            with self.assertRaises(RuntimeError):
                origin.rotation(before, addr, D, [A, B, C])
        with self.assertRaises(RuntimeError):
            origin.addresses(dict(before, extra=MAC))

    def test_reject_live_policy_drift(self):
        baseline = relay.filter_text([B, C, A]).decode().replace("nfproto ipv6", "nfproto 10")
        self.assertEqual(origin.live_template(baseline), sorted([A, B, C]))
        for s in (
            baseline.replace(A, B),
            baseline.replace("21777", "21778"),
            baseline.replace("policy accept;", "policy drop;"),
            baseline + "extra",
            baseline.replace("drop", "accept"),
        ):
            with self.assertRaises(RuntimeError):
                origin.live_template(s)
        change = origin.transaction([A, B, C, MAC]).decode()
        self.assertTrue(change.startswith("delete table inet cp_standby_d\n"))
        self.assertNotIn("flush", change)
        self.assertEqual(change.count("delete"), 1)

    def test_rotation_and_rollback_preserve_other_services(self):
        before, after = sorted([A, B, C]), sorted([A, B, C, MAC])
        state = {path: row[0] for path, row in origin.files(before).items()}
        active = before
        commands = []

        def run(*cmd, data=None):
            nonlocal active
            commands.append(cmd)
            if cmd[0] == "nft":
                self.assertIn(data, (origin.transaction(before), origin.transaction(after)))
                if "-c" not in cmd:
                    active = before if data == origin.transaction(before) else after
            else:
                self.assertEqual(cmd, ("systemctl", "daemon-reload"))

        def check_files(old, new):
            for f, (value, _) in origin.files(old).items():
                if state[f] not in (value, origin.files(new)[f][0]):
                    raise RuntimeError("external change")

        def verify(ips, pid):
            self.assertEqual(pid, "5")
            self.assertEqual(active, ips)
            check_files(ips, ips)

        with (
            patch.object(origin, "live", side_effect=lambda: active),
            patch.object(origin, "run", side_effect=run),
            patch.object(origin, "field", side_effect=lambda k: "5" if k == "MainPID" else ""),
            patch.object(origin, "validate_files", side_effect=check_files),
            patch.object(origin, "verify", side_effect=verify),
            patch.object(origin, "refresh_allowed") as refreshed,
            patch.object(Path, "read_bytes", autospec=True, side_effect=lambda p: state[p]),
            patch.object(origin, "put", side_effect=lambda p, b, m: state.update({p: b})),
        ):
            origin.apply(before, after, "5")
            self.assertEqual(active, after)
            # Recover from an interrupted write, when only one file was restored.
            state[relay.SERVICE] = relay.unit(before)
            origin.apply(after, before, "5")
            self.assertEqual(active, before)
            count = len(commands)
            state[relay.LIMIT] = b"later change"
            with self.assertRaises(RuntimeError):
                origin.apply(before, after, "5")
            self.assertEqual(len(commands), count)
        self.assertEqual(commands.count(("nft", "-f", "-")), 2)
        self.assertEqual(refreshed.call_args_list, [call(after, "5"), call(before, "5")])

    def test_running_relay_refresh_exact_addresses_and_only_own_file(self):
        full = ["127.0.0.1", A, B, C, MAC]
        allowed = " ".join(x + "/32" for x in full)
        fields = {"IPAddressAllow": allowed, "IPAddressDeny": "::/0 0.0.0.0/0", "MainPID": "5", "DropInPaths": ""}
        with (patch.object(origin, "field", side_effect=fields.get),
              patch.object(origin.os.path, "lexists", return_value=False),
              patch.object(origin, "put") as marker,
              patch.object(origin, "run") as run,
              patch.object(Path, "is_file", return_value=True),
              patch.object(Path, "is_symlink", return_value=False),
              patch.object(Path, "stat") as stat,
              patch.object(Path, "read_text") as read,
              patch.object(Path, "unlink") as unlink):
            stat.return_value.st_uid = 0
            read.return_value = "[Service]\nIPAddressAllow=" + allowed + "\nOther=value"
            with self.assertRaises(RuntimeError):
                origin.refresh_allowed(full[1:], "5")
            unlink.assert_not_called()
            read.return_value = "# generated\n[Service]\nIPAddressAllow=" + allowed
            origin.refresh_allowed(full[1:], "5")
            self.assertEqual(unlink.call_count, 2)
            self.assertEqual(marker.call_args.args[0], origin.REFRESH)
            self.assertIn(call("systemctl", "set-property", "--runtime", relay.UNIT,
                               "IPAddressAllow=" + " ".join(sorted(full))), run.call_args_list)
            self.assertEqual(run.call_args_list[-1], call("systemctl", "daemon-reload"))

    def test_recovery_requires_own_marker_and_exact_live_set(self):
        import json
        old, new = [A, B, C], [A, B, C, MAC]
        with (patch.object(origin.os.path, "lexists", return_value=True),
              patch.object(origin, "live", return_value=new) as live,
              patch.object(origin, "field", return_value="5"),
              patch.object(origin, "finish_refresh") as finish,
              patch.object(Path, "is_file", return_value=True),
              patch.object(Path, "is_symlink", return_value=False),
              patch.object(Path, "stat") as stat,
              patch.object(Path, "read_bytes") as read):
            stat.return_value.st_uid = 0
            stat.return_value.st_mode = 0o600
            read.return_value = json.dumps(dict(ips=new, pid="5")).encode()
            origin.recover_refresh(new, old, "5")
            finish.assert_called_once_with(new, "5")
            live.return_value = old
            with self.assertRaises(RuntimeError):
                origin.recover_refresh(new, old, "5")
            live.return_value = new
            read.return_value = json.dumps(dict(ips=new, pid="6")).encode()
            with self.assertRaises(RuntimeError):
                origin.recover_refresh(new, old, "5")
            self.assertEqual(finish.call_count, 1)

    def test_connector_is_additive_even_when_primary_down(self):
        for role in ("A", "B", "C", "Mac"):
            primary, other = peer.expected(role, dict(role=role, primary=B, relay=D))
            current = {url: 1 for url in primary}

            def mutate(key, _, op, url, read):
                self.assertEqual(key, role)
                self.assertFalse(read)
                if op == "add":
                    current[url] = 0
                elif op == "remove":
                    del current[url]
                else:
                    self.fail("unexpected CLI")

            with (
                patch.object(peer, "connections", side_effect=lambda role: dict(current)),
                patch.object(peer, "cli", side_effect=mutate) as cli,
            ):
                peer.converge(role, primary, other)
                peer.converge(role, primary, other)
                self.assertEqual(set(current), primary | {other})
                peer.converge(role, primary, other, remove=True)
                self.assertEqual(set(current), primary)
                self.assertEqual(
                    cli.call_args_list,
                    [
                        call(role, "connector", "add", other, read=False),
                        call(role, "connector", "remove", other, read=False),
                    ],
                )
                current["unmanaged"] = 0
                with self.assertRaises(RuntimeError):
                    peer.converge(role, primary, other)
                self.assertEqual(cli.call_count, 2)

    def test_restore_bails_on_unrelated_runtime_policy(self):
        with (
            patch.object(cut, "policy", return_value=(B, set(), D)),
            patch.object(cut, "field", return_value=MAC + "/32"),
            patch.object(cut, "run") as command,
        ):
            with self.assertRaises(RuntimeError):
                cut.undo()
            command.assert_not_called()
