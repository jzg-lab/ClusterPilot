"""Assemble the actual offline ClusterPilot preview over an isolated EasyTier network."""

from contextlib import ExitStack
from pathlib import Path
import hashlib
import json
import os
import secrets
import shutil
import ssl
import subprocess
import tempfile
import time

from easytier_lab import Lab, LocalTLS, ROOT, check, stop, wait_for


def reference_preview(directory):
    # --network must work on a clean checkout, without reading a stale preview
    # or overwriting the UI developer's copy. Run the actual JS builder against
    # the same sources, with a private output directory for this trial.
    root = ROOT / "ui"
    build = directory / "reference"
    build.mkdir(mode=0o700)
    shutil.copyfile(root / "build.mjs", build / "build.mjs")
    for name in ("node_modules", "package.json", "index.html", "app.js", "style.css"):
        (build / name).symlink_to(root / name)
    subprocess.run(["node", "build.mjs", "--preview"], cwd=build, timeout=30, check=True)
    return (build / "preview.html").read_bytes()


def run(lab):
    d = lab.directory
    source = d / "input.json"
    revision = subprocess.check_output(
        ["node", "ui/build.mjs", "--prepare", source], cwd=ROOT, timeout=30, text=True
    ).strip()
    check(revision == hashlib.sha256(source.read_bytes()).hexdigest(), "wrong input digest")
    reference = reference_preview(d)
    spool = d / "packages"
    spool.mkdir(mode=0o700)
    gate = spool / ".test-hold"
    gate.touch()
    cfg = Path(lab.node_config)
    original = json.loads(cfg.read_text())
    original["callers"][0]["preview_submit"] = True
    original["callers"].append(
        dict(source="Watch", agent="review", token_file=str(d / "watch-identity"), preview_read=True)
    )
    original["preview"] = dict(manifest_file=str(source), sha256=revision, spool=str(spool))
    original["version"] += 1
    cfg.write_text(json.dumps(original))
    lab.spawn("rust", [lab.rust_bin, cfg])
    lab.start("B")
    lab.start("C", ["B", "D"])
    lab.start("Mac", ["B", "D"])
    lab.start("Watch", ["B", "D"])
    last = lab.verify("before assembly", "B")
    lab.wait_for_forward("Watch", "B", lab.domain, d / "test-ca.pem")
    task = secrets.token_hex(16)
    records = set()
    cutoffs = {}

    def call(actor, method, status, task_id=task, ref=revision, download=False, local=False):
        token = lab.mac_service if actor == "Mac" else lab.watch_service
        port = lab.target if local else lab.forward if actor == "Mac" else lab.watch
        context = ssl.create_default_context(cafile=str(d / "test-ca.pem"))
        conn = LocalTLS(lab.domain, port, context=context, timeout=8)
        request = secrets.token_hex(16)
        url = "/v1/preview/" + task_id + ("/artifact" if download else "")
        try:
            conn.request(
                method,
                url,
                headers={
                    "Authorization": "Bearer " + token,
                    "X-Preview-Revision": ref,
                    "X-ClusterPilot-Deadline-Ms": cutoffs.setdefault(task_id, str(int(time.time()*1000)+110_000)),
                    "X-Request-ID": request,
                },
            )
            res = conn.getresponse()
            body = res.read()
            check(res.status == status, f"{actor} {method}: expected {status}, got {res.status}")
            check(res.getheader("X-Request-ID") == request, "receipt correlation failed")
            check(res.getheader("Cache-Control") == "no-store", "unexpected caching")
            records.add(request)
            if download and status == 200:
                check(res.getheader("Content-Type") == "application/octet-stream", "unsafe delivery")
                return body
            parsed = json.loads(body)
            check(parsed["request_id"] == request, "wrong request ID")
            return parsed.get("receipt", parsed)
        finally:
            conn.close()

    call("Mac", "GET", 403)
    call("Watch", "POST", 403)
    call("Mac", "POST", 409, ref="1" * 64)
    accepted = call("Mac", "POST", 202)
    repeated = call("Mac", "POST", 200)
    check(
        accepted["state"] == "accepted"
        and repeated["accepted_request_id"] == accepted["accepted_request_id"]
        and repeated["deadline_ms"] == accepted["deadline_ms"] == int(cutoffs[task]),
        "duplicate work",
    )
    call("Mac", "POST", 409, ref="1" * 64)
    call("Mac", "POST", 429, task_id=secrets.token_hex(16))
    call("Watch", "GET", 409, download=True)
    (spool / ".drain").touch()
    call("Mac", "POST", 503, task_id=secrets.token_hex(16))
    call("Mac", "POST", 200)
    # No A. Prove the old path, then the negative case with neither relay,
    # then D on both ends. No additional job submission is allowed.
    check(call("Watch", "GET", 200)["state"] == "running" and lab.path_ready("B"),
          "task not in progress on primary relay")
    start = time.monotonic()
    stop(lab.procs["B"])
    wait_for("no relay", lambda: lab.paths() == (None, None), 30)
    failed = lab.query()
    check(failed.get("error") == "unreachable" and "hostname" not in failed and
          failed["last_success_at"] == last["sampled_at"], "lost path returned a new sample")
    lab.start("D")
    lab.verify("resumed with job running", "D", 35)
    lab.wait_for_forward("Watch", "D", lab.domain, d / "test-ca.pem", 15)
    elapsed = time.monotonic() - start
    check(elapsed <= 75 and lab.path_ready("D"), "relay recovery budget exceeded")
    stop(lab.procs["go"])
    stop(lab.procs["Mac"])
    left = int(time.time() * 1000)
    active = call("Watch", "GET", 200)
    check(active["state"] == "running" and active["accepted_request_id"] == accepted["accepted_request_id"]
          and any(r["hostname"] == "Watch" and r["next_hop_hostname"] == "D"
                  for r in lab.ask("C", "route")), "independent review failed after departure")
    print("M3 B -> none", failed["request_id"], "-> D", round(elapsed, 3), "seconds", flush=True)
    gate.unlink()

    def finished():
        result = call("Watch", "GET", 200)
        return result if result["state"] == "done" else None

    final = wait_for("assembly after source departure", finished, 12)
    artifact = call("Watch", "GET", 200, download=True)
    sha = hashlib.sha256(artifact).hexdigest()
    check(
        sha == final["sha256"]
        and len(artifact) == final["size"]
        and reference == artifact,
        "offline output did not match JS build",
    )
    check(len(list(spool.glob("*.json"))) == 1, "more than one receipt")
    audit = [json.loads(line) for line in (d / "rust.jsonl").read_text().splitlines()]
    starts = [r for r in audit if r.get("result") == "admission_checked"]
    check(len(starts) == 1 and starts[0]["request_id"] == accepted["accepted_request_id"]
          and final["accepted_ms"] == accepted["accepted_ms"] <= left <= final["finished_ms"]
          and final["accepted_request_id"] == accepted["accepted_request_id"]
          and lab.procs["Mac"].poll() is not None and audit[-1]["source"] == "Watch"
          and audit[-1]["result"] == "downloaded", "independent retrieval not proven")
    print("M2 accepted", final["accepted_ms"], "source left", left, "done", final["finished_ms"],
          "Watch", audit[-1]["request_id"], "admissions", len(starts), flush=True)
    if os.environ.get("CP_PREVIEW_OUT"):
        with open(os.environ["CP_PREVIEW_OUT"], "xb") as file:
            file.write(artifact)
    print(
        f"task={task} accepted={accepted['accepted_request_id']} state={final['state']} "
        f"bytes={len(artifact)} sha256={sha}",
        flush=True,
    )

    lab.spawn("rust", [lab.rust_bin, cfg])
    wait_for("persisted receipt", lambda: call("Watch", "GET", 200) == final, 10)
    check(call("Watch", "GET", 200, download=True) == artifact, "artifact changed after restart")
    (spool / (task + ".html")).write_bytes(b"corrupted")
    check(call("Watch", "GET", 409, download=True)["error"] == "artifact_mismatch", "corruption undetected")
    (spool / ".drain").unlink()
    gate.touch()
    second = secrets.token_hex(16)
    call("Mac", "POST", 202, task_id=second, local=True)
    stop(lab.procs["rust"])
    # Deterministically simulate the crash window before an atomic rename.
    scratch = spool / ("." + second + ".json.tmp")
    scratch.write_bytes(b'{"state":')
    lab.spawn("rust", [lab.rust_bin, cfg])
    interrupted = wait_for("interrupted work", lambda: call("Watch", "GET", 200, task_id=second), 10)
    check(not scratch.exists(), "uncommitted scratch survived restart")
    check(interrupted["state"] == "interrupted" and not interrupted["sha256"], "silent replay")
    check(call("Mac", "POST", 200, task_id=second, local=True) == interrupted, "interrupted task restarted")
    rows = [json.loads(line) for line in (d / "rust.jsonl").read_text().splitlines()]
    seen = [row["request_id"] for row in rows if row["action"].startswith("preview_")]
    check(len(seen) == len(records) and set(seen) == records, "request missing from journal")
    stop(lab.procs["rust"])
    source.write_bytes(b"changed")
    bad = subprocess.run([lab.rust_bin, cfg], cwd=d, capture_output=True, timeout=5)
    check(bad.returncode and b"input digest mismatch" in bad.stderr, "unexpected manifest accepted")
    print(
        f"verified {len(seen)} audited requests, source exit, duplicate delivery, capacity, drain, "
        "interruption, restart, digest rejection and artifact integrity",
        flush=True,
    )


if __name__ == "__main__":
    with ExitStack() as stack:
        lab = Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory())))
        lab.launch_apps()
        run(lab)
