"""Native TCP contact failover between isolated trial roles, with no SSH data forwards."""
import base64
import hashlib
import secrets
import time

from easytier_lab import check, wait_for, LOOP


def run_native(lab, worker, issuer, signed, aliases, ips, release, verifier, pem, standby_dir=None, deadline=False):
    check(lab.procs["Watch"].poll() is not None, "issuer still running")
    exe = verifier.read_bytes()
    check(0 < len(exe) <= 4 * 1024 * 1024 and exe.startswith(b"\x7fELF"), "invalid verifier")
    tool = dict(binary=base64.b64encode(exe).decode(), checksum=hashlib.sha256(exe).hexdigest(),
                issuer=(issuer.signer / "public.key").read_text(), signed=signed.read_text())
    hosts = {"D": "B", "E": "standby" if standby_dir else "C"}
    site = "independent standby" if standby_dir else "Tokyo"
    pair = ("B", "C")
    service = secrets.token_hex(32)

    def common(name, host):
        base = "/opt/clusterpilot/bin" if host == "B" else "/opt/clusterpilot-member"
        other = "C" if host == "B" else "B"
        return dict(role=name, network=lab.network, ip=lab.ip[name], own=ips[host], remote=ips[other],
                    core=base + "/easytier-core", cli=(base if host == "B" else release) + "/easytier-cli",
                    target=lab.target, rpc=lab.port(), listener=lab.port(), contacts={}, split=True)

    contacts = {}
    for name, host in hosts.items():
        cfg = common(name, host)
        if host == "standby":
            cfg.update(core=standby_dir+"/easytier-core", cli=standby_dir+"/easytier-cli",
                       second_origin=ips["C"], extra_peers=[ips["C"]])
        cfg.update(expected=[lab.ip[n] for n in pair], native=True, verifier=tool,
                   network_secret=lab.secret, local_key=lab.keys[name])
        contacts[name] = worker(lab, name, aliases[host], cfg)

    def review(d="match", e="match"):
        issuer.review({"D": d, "E": e}, {k: v.call("observation") for k, v in contacts.items()})

    review()
    contacts["D"].call("open")
    members = {}
    for name in reversed(pair):
        cfg = common(name, name)
        other = "C" if name == "B" else "B"
        endpoints = [f"tcp://{LOOP}:{w.local_port}" if hosts[role] == name else
                     f"tcp://{ips[hosts[role]]}:{w.port}" for role, w in contacts.items()]
        if standby_dir:
            cfg["extra_peers"] = [ips["standby"]]
            if name == "C":
                endpoints[1] = f"tcp://{ips['standby']}:{contacts['E'].local_port}"
        cfg.update(native=endpoints, credential=issuer.credentials[name], pem=pem, service=service,
                   other=other, other_ip=lab.ip[other],
                   app=release + ("/clusterpilot" if name == "B" else "/clusterpilot-node"))
        if name == "B":
            cfg.update(controller=lab.port(), target_ip=lab.ip["C"], forward=lab.port(),
                       agent=secrets.token_hex(32))
        else:
            cfg["deadline"] = deadline
            cfg["tls_key"] = (lab.directory / "trial.key").read_text()
        members[name] = worker(lab, name, aliases[name], cfg)
    b, c = members["B"], members["C"]
    seen, pending = set(), set()

    def receipts():
        entries = c.call("receipts")["rows"]
        by_id = {r["request_id"]: r for r in entries}
        check(len(entries) == len(by_id), "duplicate target records")
        for key in sorted(pending & by_id.keys()):
            late = by_id[key]
            print("late receipt", key, late["result"], late["sampled_at"], flush=True)
            if deadline:
                check(late["result"] == "request_expired" and late["sampled_at"] is None
                      and late["digest"] == hashlib.sha256(b"").hexdigest(), "late read executed")
            pending.remove(key)
        return by_id

    def path(role):
        for w in (b, c):
            p = w.call("observe")
            if not (p["local"] and p["cost"] == "relay(2)" and p["hop"] == role):
                return False
        r = contacts[role].call("links")
        return r["ready"] and r["local_active"] and r["active"]

    def success(label, role, timeout=60):
        begin = time.monotonic()
        def probe():
            if not path(role):
                return None
            row = b.call("query")
            if row["result"] == "unreachable":
                check(row["empty"] and row["request_id"] not in seen, "stale or reused response")
                seen.add(row["request_id"])
                pending.add(row["request_id"])
                print(label, role, "unreachable before recovery", row["request_id"], row["elapsed_ms"], flush=True)
                return None
            return row

        r = wait_for(label, probe, timeout)
        target = receipts()[r["request_id"]]
        print(label, r["result"], r["request_id"], "target", target["request_id"], flush=True)
        check(r["result"] == "ok" and r["fresh"] and r["request_id"] not in seen
              and all(r[k] == v for k, v in target.items())
              and [r[k] for k in ("agent", "source", "node", "action")] == ["observer", "B", "C", "hostname"]
              and path(role), "unexpected sample, route or audit")
        seen.add(r["request_id"])
        print(label, role, round(time.monotonic()-begin, 2), "s", r["request_id"], r["sampled_at"],
              r["elapsed_ms"], "ms", flush=True)
        return r

    def cold():
        for w in (b, c):
            check(w.call("cold", 25)["stage"] == "restarted", "cold startup failed")

    def outage(last):
        wait_for("no route", lambda: all(w.call("observe")["cost"] == "missing" for w in (b, c)), 35)
        r = b.call("query")
        check(r["result"] == "unreachable" and r["empty"] and not r["fresh"]
              and r["history"] == last["sampled_at"] and r["request_id"] not in seen
              and r["request_id"] not in receipts(), "outage audit mismatch")
        pending.add(r["request_id"])
        seen.add(r["request_id"])
        print("no route, history retained", r["request_id"], r["elapsed_ms"], "ms", flush=True)

    def publish(name, update):
        check(contacts[name].call("publish " + update.read_text(), 25)["stage"] == "restarted",
              "contact publication failed")

    d, e = contacts["D"], contacts["E"]
    try:
        success("only Hong Kong", "D", 30)
        available = True
    except TimeoutError:
        state = d.call("links")
        check(state["joined"] == [True, False] and not state["attempts"],
              "unexpected D state")
        print("Hong Kong ingress unavailable, only local member joined, no remote admission", flush=True)
        available = False
    d.call("close")
    e.call("open")
    success("only " + site, "E")
    cold()
    success("both callers and mesh restarted", "E")
    check(e.call("restart", 25)["stage"] == "restarted", "contact restart failed")
    review()
    last = success(site + " restarted", "E")
    e.call("close")
    outage(last)
    if available:
        d.call("open")
        last = success("Hong Kong restored", "D")
        d.call("close")
    update, _ = issuer.publish(2, ["B"], ttl=280)
    publish("D", update)
    review(e="behind")
    publish("E", update)
    review()
    cold()
    for name in (["D", "E"] if available else ["E"]):
        contact = contacts[name]
        contact.call("open")
        wait_for("retained B", lambda: contact.call("links")["joined"][0], 35)
        end = time.monotonic()+10
        while time.monotonic() < end:
            check(contact.call("links")["joined"] == [True, False], "withdrawn C returned")
            time.sleep(0.4)
        outage(last)
        print(name, "retained B, C absent during 10s and could not receive a request", flush=True)
        contact.call("close")
    restore, _ = issuer.publish(3, pair, ttl=160)
    for name in ("E", "D"):
        publish(name, restore)
    review()
    e.call("open")
    success("v3 restored", "E")
    # Queued reads need not arrive in order with the restored request.
    end = time.monotonic() + 5
    while pending and time.monotonic() < end:
        receipts()
        time.sleep(0.5)
    check(set(receipts()) == seen - pending, "unreconciled target audit")
    print("requests", len(seen), "unconfirmed on target", len(pending), flush=True)
    print("native relays confirmed", 2 if available else 1, "of 2", flush=True)
    check(available, "Hong Kong ingress not available, dual relay trial incomplete")
