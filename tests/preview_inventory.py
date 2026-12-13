"""Exercise actual opt-in Rust task state -> local witness -> Go exit preview.

All providers, submitters and signing identities are temporary. B here is a
second test process, not the production relay. There are no remote connections.
"""
from contextlib import ExitStack
from pathlib import Path
import hashlib
import json
import os
import secrets
import subprocess
import tempfile

from easytier_lab import ROOT, check, stop
from preview_handoff import Provider


def digest(data):
    return hashlib.sha256(data).hexdigest()


def run(base, stack):
    binary = base / "links"
    web = ROOT / "deploy/web"
    subprocess.run(["go", "build", "-o", binary, "./cmd/clusterpilot-links"], check=True, cwd=web)
    revision = subprocess.check_output(
        ["node", "ui/build.mjs", "--prepare", base / "input.json"], text=True, cwd=ROOT
    ).strip()
    c = Provider(stack, base, "C", revision)
    b = Provider(stack, base, "B", revision)
    task = secrets.token_hex(16)
    c.call("Mac", task, [202])
    receipt = c.completed(task)
    html = c.call("Watch", task, [200], download=True)
    raw = (c.spool / (task + ".json")).read_bytes()
    check(json.loads(raw) == receipt and digest(html) == receipt["sha256"], "bad initial archive")
    service = digest(json.dumps(["preview-build-v1", revision, "Mac", "project"], separators=(",", ":")).encode())
    catalog = dict(generation=8, domains=dict(A="hub", B="hk", C="tokyo", Mac="other"), items=[
        dict(id="preview-build", kind="service", owner="C", revision=service, allowed=["B"]),
        dict(id="preview-" + task, kind="replica", owner="C", revision=digest(raw), allowed=["B"]),
    ])

    def invoke(p, action, *args, data=None, deny=False):
        r = subprocess.run([binary, action, *args], cwd=p.path, capture_output=True, timeout=8,
                           env=dict(os.environ, CREDENTIALS_DIRECTORY=str(p.path)),
                           input=b"" if data is None else json.dumps(data, separators=(",", ":")).encode())
        check((r.returncode != 0) == deny and (not deny or not r.stdout), f"unexpected result {p.name} {action}")
        return r.stdout.strip()

    binding = invoke(c, "catalog", data=catalog).decode()
    keys = {}
    for p in (b, c):
        stop(p.proc)
        for name in ["private", "archive"]:
            (p.path / name).mkdir(mode=0o700)
        endpoints = p.path / "endpoints.json"
        endpoints.write_text(json.dumps(dict(role=p.name, primary="192.0.2.7", relay="192.0.2.9")))
        endpoints.chmod(0o600)
        invoke(p, "init")
        keys[p.name] = invoke(p, "public").decode()
        p.cfg["preview"]["inventory"] = dict(directory="private", archive="archive", catalog=binding,
                                             source="Mac", agent="project")
        p.start(stack)

    def witness(p, deny=False, plan=catalog):
        raw = invoke(p, "witness-preview", p.path / "private", data=plan, deny=deny)
        if not deny:
            check(all(s.encode() not in raw for s in [*p.tokens.values(), "project", "token", "sha256"]),
                  "private data exported")
            return json.loads(raw)

    trials = {}

    def save(label):
        trials[label] = {p.name: witness(p) for p in [c, b]}

    save("initial")
    witness(b, deny=True, plan=dict(catalog, generation=9))
    cue = secrets.token_hex(16)
    c.hold.touch()
    admitted = c.call("Mac", cue, [202])
    c.drain.touch()
    save("draining")
    check(c.call("Other", secrets.token_hex(16), [503])["error"] == "draining", "new task admitted")
    holding = secrets.token_hex(16)
    b.hold.touch()
    b.call("Mac", holding, [202])
    save("busy")
    check(b.call("Other", secrets.token_hex(16), [429])["error"] == "busy", "slot reused")
    b.hold.unlink()
    b.completed(holding)
    archive = b.path / "archive"
    (archive / (task + ".json")).write_bytes(raw)
    art = archive / (task + ".html")
    art.write_bytes(b"truncated")
    witness(b, deny=True)
    art.write_bytes(html)
    save("archived")
    stop(c.proc)
    witness(c, deny=True)
    c.hold.unlink()
    c.start(stack)
    final = c.call("Watch", cue, [200], get=True)
    check(final["state"] == "interrupted" and final["accepted_request_id"] == admitted["accepted_request_id"],
          "interrupted task was lost or replayed")
    save("unsettled")
    stop(b.proc)
    b.cfg["version"] += 1
    b.cfg["callers"][0]["preview_submit"] = False
    b.start(stack)
    save("revoked")
    check(b.call("Mac", secrets.token_hex(16), [403])["error"] == "forbidden", "withdrawal ignored")
    evidence = base / "fixture.json"
    evidence.write_text(json.dumps(dict(keys=keys, catalog=catalog, trials=trials, task=cue)))
    subprocess.run(["go", "test", "-count=1", "-run", "^TestLivePreviewWitness$", "."], cwd=web,
                   check=True, env=dict(os.environ, CP_TEST_PREVIEW_WITNESS=str(evidence)))
    # Re-use the same approved catalog, hosts and local witness identities
    # on a clean, settled pair. The interrupted trial is never replayed.
    from preview_transfer import connect, initialize, invoke as decision
    nested = base / "pair"
    nested.mkdir(mode=0o700)
    (nested / "input.json").write_bytes((base / "input.json").read_bytes())
    c2, b2 = [Provider(stack, nested, name, revision) for name in ("C", "B")]
    peers = {p.name: initialize(p) for p in (c2, b2)}
    for p, other in ((c2, b2), (b2, c2)):
        connect(p, stack, peers[other.name], binding)
    change = dict(generation=1, change=secrets.token_hex(16))
    pair_id = secrets.token_hex(16)
    c2.call("Mac", pair_id, [202])
    c2.completed(pair_id)
    decision(c2, "drain", **change)
    decision(b2, **decision(c2, "export", task=pair_id, **change))
    reserved = decision(b2, "reserve", proof=decision(c2, "offer", **change))
    sealed = decision(c2, "retire", proof=reserved)

    def read_pair():
        return {p.name: json.loads(invoke(owner, "witness-preview", p.path / "private", data=catalog))
                for p, owner in ((c2, c), (b2, b))}

    pending = read_pair()
    decision(b2, "activate", proof=sealed)
    evidence.write_text(json.dumps(dict(keys=keys, catalog=catalog, pending=pending, active=read_pair())))
    subprocess.run(["go", "test", "-count=1", "-run", "^TestLivePairedWitness$", "."], cwd=web,
                   check=True, env=dict(os.environ, CP_TEST_PREVIEW_WITNESS=str(evidence)))
    print("paired transfer verified with signed evidence", pair_id, change["change"], flush=True)
    print("live signed inventory verified", task, "interrupted once", cue, "request", admitted["accepted_request_id"],
          flush=True)


if __name__ == "__main__":
    # macOS limits Unix socket path length.
    with ExitStack() as stack:
        run(Path(stack.enter_context(tempfile.TemporaryDirectory(dir="/tmp"))), stack)
