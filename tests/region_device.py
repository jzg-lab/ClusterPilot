"""Verify that the target alone can retire a device route while EasyTier stays up."""
import json
import os
from pathlib import Path
import select
import socket
import ssl
import time
from easytier_lab import LocalTLS, check, wait_for, stop
from device_links import profile


def withdraw_device(lab, c, d, devices, active, revoked, local_read, path):
    check(c.call("device-check")["version"] == devices.call("check", "Mac")["version"] == 1,
          "offline roster lost")
    # Keep a fully negotiated inner HTTPS stream alive across device withdrawal.
    ctx = ssl.create_default_context(cafile=str(lab.directory / "trial.pem"))
    baseline = c.call("receipts")["rows"]
    check(baseline and path(), "no verified baseline")
    attempts = 0
    def ready():
        nonlocal attempts
        attempts += 1
        channel = LocalTLS(lab.domain, local_read, context=ctx, timeout=8)
        try:
            channel.connect()
            if select.select([channel.sock], [], [], .2)[0]:
                # Consume TLS 1.3 post-handshake tickets without sending a job.
                channel.sock.settimeout(.35)
                try:
                    channel.sock.recv(1)
                    channel.close()
                    return False
                except socket.timeout:
                    pass
                finally:
                    if channel.sock:
                        channel.sock.settimeout(8)
            return channel
        except (ConnectionError, ssl.SSLEOFError, socket.timeout):
            channel.close()
            return False
    established = wait_for("live inner TLS before device withdrawal", ready, 45)
    lab.stack.callback(established.close)
    print("control handshakes before withdrawal", attempts, flush=True)
    start = time.monotonic()
    check(c.call("device-apply " + revoked.read_text())["version"] == 2, "target did not take revocation")
    try:
        check(established.sock.recv(1) == b"", "unexpected bytes after withdrawal")
    except (ConnectionResetError, ssl.SSLEOFError):
        pass
    elapsed = time.monotonic() - start
    check(elapsed < 8 and path(), "old channel not closed or no longer a valid control")
    print("revoked in-flight device stream ms", round(elapsed * 1000), flush=True)
    check(c.call("device-replay " + active.read_text())["stage"] == "rejected", "replay accepted")

    seen = set()

    def observe_refusal(stage):
        check(devices.call("check", "Mac")["version"] == 1 and c.call("device-check")["version"] == 2,
              "stale client or local denial not simulated")
        wait_for("recovered underlying route", path, 65)
        check(d.call("members")["empty"], "unexpected relay authority")
        check(c.call("receipts")["rows"] == baseline, "target unexpectedly sampled")
        before = c.call("device-check")
        check(before["routes"] == 0, "route was not withdrawn")
        result = lab.query()
        check(result.get("error") == "unreachable" and "hostname" not in result and not result.get("sampled_at"),
              "expected transport refusal without service data")
        check(result["request_id"] not in seen, "reused read request")
        seen.add(result["request_id"])
        records = [json.loads(row) for row in (lab.directory / "mac.jsonl").read_text().splitlines()]
        matches = [r for r in records if r["request_id"] == result["request_id"]]
        check(len(matches) == 1 and matches[0]["result"] == "unreachable" and not matches[0].get("sampled_at"),
              "unexpected source result")
        check(path() and c.call("receipts")["rows"] == baseline, "late sampling or underlying route down")
        after = c.call("device-check")
        if after["rejected"] <= before["rejected"]:
            print(stage, result["request_id"], "source only, not counted as device refusal", flush=True)
            return False
        print(stage, result["request_id"], "local refusal at C, no service call, transport still up", flush=True)
        return True

    def denied(stage):
        for _ in range(3):
            if observe_refusal(stage):
                return
            # Discard idle HTTP state. Only new read-only IDs count, never
            # infer remote denial from a broken keepalive.
            stop(lab.procs["caller"])
            lab.spawn("caller", [str(Path(os.environ["CP_CONTROLLER"]).resolve()), "controller", "source.json"])
            def ready():
                with socket.create_connection(("127.0.0.1", lab.local), timeout=1):
                    return True
            wait_for("cold caller", ready, 8)
        raise RuntimeError("no refusal observed at C, inconclusive")

    denied("old client")
    stop(lab.procs["device-Mac"])
    check(c.call("cold")["stage"] == "restarted", "target did not restart")
    devices.serve("Mac", profile(True, local_read, lab.forward))
    denied("cold restart")
    check(c.call("device-replay " + active.read_text())["stage"] == "rejected", "cold replay accepted")
    print("devices kept original keys, relay enrollment empty", flush=True)
