"""Mac and Tokyo are the only ordinary devices. Remove Hong Kong completely.

Two independently sandboxed contacts see only temporary signed public projections.
Both SSH sessions to the contacts have forwarding disabled. No host routes or
production access lists are changed. The only job assembles the offline UI.
"""

import base64
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import secrets
import socket
import ssl
import subprocess
import time
from urllib import request

from easytier_lab import LOOP, LocalTLS, check, stop, wait_for


def source_address(alias, extra=()):
    # Accept traffic only from the exact IPv4 observed on this verified admin connection.
    opts = [
        "BatchMode=yes",
        "StrictHostKeyChecking=yes",
        "IdentitiesOnly=yes",
        "ForwardAgent=no",
        "ClearAllForwardings=yes",
        "ConnectTimeout=20",
        "ControlPath=none",
        "LogLevel=ERROR",
    ]
    raw = subprocess.check_output(
        ["ssh", "-T", *["-o" + s for s in opts], *extra, alias, 'printf "%s" "${SSH_CONNECTION%% *}"'],
        text=True,
        timeout=30,
        stderr=subprocess.DEVNULL,
    )
    addr = ipaddress.IPv4Address(raw)
    check(addr.is_global, "Mac must use a known global IPv4")
    return str(addr)


def run_mac(lab, worker, issuer, signed, aliases, ips, release, verifier, pem, standby_dir, preview, direct=False):
    check(lab.procs["Watch"].poll() is not None, "issuer still running")
    exe = verifier.read_bytes()
    check(0 < len(exe) <= 4 * 1024 * 1024 and exe.startswith(b"\x7fELF"), "invalid verifier")
    tool = dict(
        binary=base64.b64encode(exe).decode(),
        checksum=hashlib.sha256(exe).hexdigest(),
        issuer=(issuer.signer / "public.key").read_text(),
        signed=signed.read_text(),
    )
    contacts = {}
    for role, host, base in (("D", "B", "/opt/clusterpilot/bin"), ("E", "standby", standby_dir)):
        origin = source_address(aliases[host])
        check(origin not in ips.values(), "Mac origin must be independent")
        cfg = dict(
            role=role,
            network=lab.network,
            ip=lab.ip[role],
            own=ips[host],
            remote=ips["C"],
            core=base + "/easytier-core",
            cli=base + "/easytier-cli",
            target=lab.target,
            rpc=lab.port(),
            listener=lab.port(),
            contacts={},
            split=True,
            extra_peers=[origin],
            second_origin=origin,
            expected=[lab.ip["Mac"], lab.ip["C"]],
            native=True,
            verifier=tool,
            network_secret=lab.secret,
            local_key=lab.keys[role],
        )
        contacts[role] = worker(lab, role, aliases[host], cfg)
        lab.url[role] = f"tcp://{ips[host]}:{contacts[role].local_port}"
    d, e = contacts.values()
    issuer.review({"D": "match", "E": "match"}, {r: w.call("observation") for r, w in contacts.items()})
    d.call("open")
    service = secrets.token_hex(32)
    job = preview.configure("C")
    job["review_source"] = "Mac"
    cfg = dict(
        role="C",
        network=lab.network,
        ip=lab.ip["C"],
        own=ips["C"],
        remote=ips["B"],
        core="/opt/clusterpilot-member/easytier-core",
        cli=release + "/easytier-cli",
        target=lab.target,
        rpc=lab.port(),
        listener=lab.port(),
        contacts={},
        split=True,
        extra_peers=[ips["standby"]],
        native=[f"tcp://{ips['B']}:{d.port}", f"tcp://{ips['standby']}:{e.port}"],
        credential=issuer.credentials["C"],
        pem=pem,
        service=service,
        other="Mac",
        other_ip=lab.ip["Mac"],
        deadline=True,
        caller="Mac",
        job=job,
        tls_key=(lab.directory / "trial.key").read_text(),
    )
    if direct:
        origin=source_address(aliases["C"])
        check(origin not in ips.values(),"unexpected common network origin")
        cfg.update(direct_origin=origin,split=False)
        cfg["extra_peers"].append(origin)
    c = worker(lab, "C", aliases["C"], cfg)
    root = lab.directory
    lab.agent = secrets.token_hex(32)
    lab.dest = "C"
    lab.opener = request.build_opener(request.ProxyHandler({}))
    (root / "agent").write_text(lab.agent)
    (root / "observer").write_text(service)
    (root / "source.json").write_text(
        json.dumps(
            dict(
                source="Mac",
                listen=f"{LOOP}:{lab.local}",
                audit_file="mac.jsonl",
                agents=dict(observer=dict(token_file="agent", nodes=["C"])),
                nodes=dict(
                    C=dict(
                        endpoint=f"https://trial-c.invalid:{lab.forward}",
                        private_ip=LOOP,
                        ca_file="trial.pem",
                        agent_token_files={"observer": "observer"},
                    )
                ),
            )
        )
    )

    def start(roles):
        lab.start("Mac", roles, auto=direct, credential=issuer.credentials["Mac"])
        lab.spawn("caller", [str(Path(os.environ["CP_CONTROLLER"]).resolve()), "controller", "source.json"])

        def ready():
            with socket.create_connection((LOOP, lab.local), timeout=1):
                return True

        wait_for("Mac caller", ready, 6)

    def direct_path():
        if not any(p["ipv4"]==lab.ip["C"] and p["cost"]=="p2p" for p in lab.ask("Mac","peer")):
            return False
        if not any(r["hostname"]=="C" and r["next_hop_hostname"]=="DIRECT" for r in lab.ask("Mac","route")):
            return False
        state=c.call("observe")
        return state["cost"]=="p2p" and state["hop"]=="DIRECT" and c.call("state")["active"]>0

    def path(role, timeout=50):
        if role=="DIRECT":
            wait_for("direct at both ends",direct_path,timeout)
            return
        lab.wait_for_forward("Mac", role, "trial-c.invalid", root / "trial.pem", timeout)
        state = c.call("observe")
        links = contacts[role].call("links")
        check(
            state["cost"] == "relay(2)"
            and state["hop"] == role
            and state["local"]
            and links["ready"]
            and links["active"]
            and links["local_active"],
            "route differs on C or relay",
        )

    def sample(role, label):
        path(role)
        result = lab.query()
        key = result["request_id"]
        check("hostname" in result, f"read failed {key}, {result.get('error')}")
        local = [json.loads(x) for x in (root / "mac.jsonl").read_text().splitlines()]
        rows = [x for x in c.call("receipts")["rows"] if x["request_id"] == key]
        check(
            len(rows) == 1
            and local[-1]["request_id"] == key
            and rows[0]["result"] == "ok"
            and rows[0]["source"] == "Mac"
            and local[-1]["agent"] == rows[0]["agent"] == "observer"
            and local[-1]["hostname"] == result["hostname"]
            and hashlib.sha256(result["hostname"].encode()).hexdigest() == rows[0]["digest"]
            and local[-1]["sampled_at"] == rows[0]["sampled_at"] == result["sampled_at"],
            "Mac audit mismatch",
        )
        path(role)
        print(label, role, key, result["sampled_at"], flush=True)

    def read(download=False):
        rid = secrets.token_hex(16)
        ctx = ssl.create_default_context(cafile=str(root / "trial.pem"))
        conn = LocalTLS("trial-c.invalid", lab.forward, context=ctx, timeout=30)
        try:
            url = "/v1/preview/" + preview.key + ("/artifact" if download else "")
            conn.request(
                "GET", url, headers={"X-Request-ID": rid, "Authorization": "Bearer " + preview.review}
            )
            res = conn.getresponse()
            data = res.read(4 * 1024 * 1024 + 1)
            check(res.status == 200 and res.getheader("X-Request-ID") == rid, "bad review response")
            if download:
                check(
                    res.getheader("Content-Type") == "application/octet-stream", "bad artifact media type"
                )
                return rid, data
            value = json.loads(data)
            r = value["receipt"]
            check(
                value["request_id"] == rid
                and r["task_id"] == preview.key
                and r["accepted_request_id"] == preview.request
                and r["revision"] == preview.revision,
                "bad receipt identity",
            )
            return rid, r
        finally:
            conn.close()

    begin=time.monotonic()
    start(["D", "E"])
    if direct:
        try:
            path("DIRECT",85)
        except TimeoutError:
            print("no direct transport",c.call("observe"),c.call("state"),flush=True)
            raise
        print("automatic direct after",round(time.monotonic()-begin,2),"s",flush=True)
        sample("DIRECT","Mac first direct")
        c.call("close")
    sample("D", "Mac via Hong Kong")
    preview.start(issuer, already_connected=True,keep_connected=direct)
    original=(lab.procs["Mac"],lab.procs["caller"])
    if not direct:
        stop(lab.procs["caller"])
    before = time.monotonic()
    d.close()
    check(d.proc.returncode == 0, "Hong Kong unit still running")
    e.call("open")
    if not direct:
        start(["E"])
    path("E")
    if direct:
        check(all(p.poll() is None for p in original),"Mac process exited during failover")
        print("same Mac processes and peer configuration",flush=True)
    rid, active = read()
    check(active["state"] == "running", "job did not survive exit")
    print("only independent relay, continued", round(time.monotonic() - before, 2), "s", rid, flush=True)
    release_stamp = c.call("release")
    check(release_stamp["running"], "job already stopped")

    def done():
        key, value = read()
        return (key, value) if value["state"] == "done" else None

    finished, receipt = wait_for("independent completion", done, 20)
    download, data = read(True)
    path("E")
    check(
        data == preview.local
        and len(data) == receipt["size"]
        and hashlib.sha256(data).hexdigest() == receipt["sha256"]
        and receipt["finished_ms"] >= release_stamp["at"],
        "bad preview result",
    )
    evidence = c.call("evidence")
    ids = {r["request_id"]: r for r in evidence["entries"]}
    check(
        evidence["receipts"] == 1
        and len(ids) == len(evidence["entries"])
        and sum(r["result"] == "admission_checked" for r in ids.values()) == 1
        and ids[preview.request]["result"] == "admission_checked"
        and ids[preview.repeat]["result"] == "existing"
        and all(
            ids[k]["agent"] == "review" and ids[k]["source"] == "Mac" for k in (rid, finished, download)
        )
        and ids[download]["result"] == "downloaded",
        "bad audit",
    )
    print("one receipt", receipt["finished_ms"], len(data), receipt["sha256"], download, flush=True)
    sample("E", "independent Mac after contact exit")
    if direct:
        check(c.call("state")["active"]==0,"direct path did not close")
        begin=time.monotonic()
        print("reopening direct transport",c.call("open"),flush=True)
        path("DIRECT",390)
        print("direct recovered after",round(time.monotonic()-begin,2),"s",flush=True)
        sample("DIRECT","direct recovery")
        check(all(p.poll() is None for p in original),"Mac restarted during automatic recovery")
        c.call("close")
    stop(lab.procs["caller"])
    stop(lab.procs["Mac"])
    check(c.call("cold", 25)["stage"] == "restarted", "Tokyo cold restart failed")
    check(e.call("restart", 25)["stage"] == "restarted", "standby restart failed")
    start(["D","E"] if direct else ["E"])
    sample("E", "Mac and Tokyo and contact restarted")
    after, again = read()
    check(again == receipt, "restart lost preview receipt")
    print("after restart, same receipt", after, flush=True)
    c.close()
    e.close()
    check(c.proc.returncode == e.proc.returncode == 0, "trial workers did not exit")
    if os.getenv("CP_PREVIEW_OUT"):
        with open(os.environ["CP_PREVIEW_OUT"], "xb") as out:
            out.write(data)
    print("Mac verified after shutdown", hashlib.sha256(data).hexdigest(), flush=True)
