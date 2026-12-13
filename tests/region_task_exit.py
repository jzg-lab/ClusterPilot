"""One disposable fixed preview, separate submit and review identities.

A never joins this temporary network. B and D are forward-only. Only the
lab build of the local Rust worker supports this project fixture.
"""
import hashlib
import json
import secrets
import ssl
import time

from easytier_lab import LocalTLS, check, stop, wait_for


def exercise(mode, lab, preview, b, c, d, path):
    primary, standby = "PublicServer_B", "PublicServer_D"
    tls = ssl.create_default_context(cafile=str(lab.directory / "trial.pem"))

    def review(download=False):
        rid = secrets.token_hex(16)
        conn = LocalTLS(lab.domain, lab.forward, context=tls, timeout=30)
        try:
            conn.request("GET", "/v1/preview/" + preview.key + ("/artifact" if download else ""),
                         headers={"X-Request-ID": rid, "Authorization": "Bearer " + preview.review})
            result = conn.getresponse()
            raw = result.read(4 * 1024 * 1024 + 1)
            check(result.status == 200 and result.getheader("X-Request-ID") == rid, "unconfirmed review")
            if download:
                check(result.getheader("Content-Type") == "application/octet-stream", "bad media type")
                return rid, raw
            value = json.loads(raw)
            receipt = value["receipt"]
            check(value["request_id"] == rid and receipt["accepted_request_id"] == preview.request
                  and receipt["revision"] == preview.revision and receipt["task_id"] == preview.key
                  and receipt["source"] == "Mac" and receipt["agent"] == "build", "different task")
            return rid, receipt
        finally:
            conn.close()

    check(path(primary) and b.call("members")["empty"] and d.call("members")["empty"], "unexpected issuer")
    preview.start(None, already_connected=True, keep_connected=True, via=primary)
    check(path(primary), "task did not traverse B")
    first, active = review()
    check(active["state"] == "running" and path(primary), "no running task before exit")
    original = lab.procs["Mac"]
    stop(lab.procs["caller"])
    if mode == "source":
        stop(original)
        check(original.poll() is not None, "source process still present")
        print("trial source left", int(time.time()*1000), flush=True)
    begin = time.monotonic()
    b.close()
    lab.primary_stop.set()
    check(b.proc.poll() == 0, "B not stopped")
    print("trial B left", int(time.time()*1000), flush=True)
    if mode == "source":
        # Require a completed receipt on C before allowing the origin to return.
        release = c.call("release")
        check(release["running"], "lost work before release")
        done = wait_for("completion while source absent",
                        lambda: c.call("terminal").get("finished_ms"), 15)
        check(original.poll() is not None and done >= release["at"], "source required for completion")
        print("finished without origin or either relay", done, flush=True)
    d.call("open")
    if mode == "source":
        lab.start("Mac", ["D"], outbound_only=True)
    wait_for("both endpoints selected D", lambda: path(standby), 65)
    lab.wait_for_forward("Mac", standby, lab.domain, lab.directory / "trial.pem", 12)
    resumed, current = review()
    delay = time.monotonic() - begin
    check(delay <= 75 and path(standby) and d.call("members")["empty"], "failed D handoff")
    if mode == "relay":
        check(current["state"] == "running" and original.poll() is None
              and lab.procs["Mac"] is original, "task or endpoint did not survive relay exit")
        release = c.call("release")
        check(release["running"], "job no longer running")
    else:
        check(current["state"] == "done" and current["finished_ms"] == done, "not original result")
    print("continued on D", mode, round(delay, 3), resumed, current["state"], flush=True)

    def finished():
        key, value = review()
        return (key, value) if value["state"] == "done" else None

    final, receipt = wait_for("final receipt", finished, 20)
    downloaded, data = review(True)
    check(receipt["finished_ms"] >= release["at"] and receipt["accepted_ms"] == active["accepted_ms"]
          and len(data) == receipt["size"] and data == preview.local
          and hashlib.sha256(data).hexdigest() == receipt["sha256"], "output mismatch")
    evidence = c.call("evidence")
    records = {r["request_id"]: r for r in evidence["entries"]}
    check(evidence["receipts"] == 1 and len(records) == len(evidence["entries"])
          and sum(r["result"] == "admission_checked" for r in records.values()) == 1
          and records[preview.request]["result"] == "admission_checked"
          and records[preview.repeat]["result"] == "existing"
          and all(records[k]["source"] == "Mac" and records[k]["agent"] == "review"
                  for k in (first, resumed, final, downloaded))
          and records[downloaded]["result"] == "downloaded" and path(standby), "ambiguous completion")
    print("single receipt", preview.key, receipt["accepted_ms"], receipt["finished_ms"],
          len(data), receipt["sha256"], downloaded, flush=True)
