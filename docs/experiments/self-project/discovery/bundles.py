"""Offline owner actions against an isolated fleet. No credentials or live reads."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[4]
WORK = ROOT / "deploy/web/workspace"
READER = ROOT / "node-rs/target/debug/clusterpilot-services"


def role(name, identity, scope="gallery", source="compose"):
    return dict(role=name, identity=identity, scope=scope, source=source,
                instances=1, running=1, state="running")


def run(folder, previous=None):
    config = folder / "test.json"
    now = int(time.time())
    config.write_text(json.dumps([dict(node="C", profile="exampleC", until=now + 600,
                                      units={}, sources=["compose", "docker"])]))
    rows = [role("job-" + str(i), "instance-" + str(i)) for i in range(8)]
    rows += [role("web", None, "gallery"), role("worker", "standalone", "docker", "docker"),
             role("data", "standalone", "docker", "docker")]

    def packet(token, timestamp):
        coverage = [dict(source=name, ok=True, count=sum(r["source"] == name for r in rows))
                    for name in ("compose", "docker")]
        return dict(node="C", request_id=token * 32,
                    services=dict(profile="exampleC", coverage=coverage, items=rows, observed=timestamp))

    def command(mode, reader):
        return [reader, mode, config, folder]

    subprocess.run(command("--seed", previous or READER), cwd=WORK, check=True, capture_output=True,
                   input=json.dumps([packet("1", now - 5)]).encode(), timeout=20)

    def call(message, reader=READER):
        # Restart the shared reader every time, with its original database.
        result = subprocess.run(command("--fleet", reader), cwd=WORK, check=True, capture_output=True,
                                input=(json.dumps(message) + "\n").encode(), timeout=20)
        return json.loads(result.stdout)

    if previous:
        from migrate_service_inventory import migrate
        source = folder/"services.sqlite"
        source.rename(folder/"legacy.sqlite")
        migrate(folder/"legacy.sqlite", source)

    def view():
        ws = call({"owner": "workspace"})
        scan, = ws["inventories"]
        assert "items" not in scan and "bundles" not in scan
        detail = call({"owner":{"inventory":{"id":scan["device"],"at":ws["at"]}}})
        assert detail.pop("at") == ws["at"] and detail["request"] == scan["request"]
        scan.update(detail)
        return ws["at"], scan

    def change(items, op="assign"):
        request = dict(op=op, device=scan["device"], at=at, request=scan["request"],
                       services=items, projects=[1] if op == "assign" else [])
        return call({"owner": {"service": request}})

    at, scan = view()
    ref = dict(id=scan["device"], at=at)
    plane = dict(op="plane", plane={"layer": "hosts"}, after=None, limit=256)
    details = dict(op="details", object=ref, wiki=False)
    hop = dict(op="explore", walk=dict(root=ref, steps=[dict(direction="incoming", kind="hosted_on")],
                                      repeat=False), budget=dict(scans=2048, output=128))
    reads = [plane, hop, details]

    def directory(queries, **extra):
        return call({"owner": dict(directory=queries, **extra)})

    pages = directory(reads)["pages"]
    assert len(pages) == len(reads)
    for query, page in zip(reads, pages):
        single = call({"owner": {"read": query}})["answer"]
        for key in ("at", "nodes", "facts", "fields", "truncated", "scanned"):
            assert page.get(key) == single.get(key), key
    assert len(directory([plane] * 8)["pages"]) == 8
    for bad in ([], [plane] * 9, [dict(plane, limit=257)], [dict(details, wiki=True)],
                [dict(hop, walk=dict(hop["walk"], repeat=True))], [plane, dict(op="owner", object=ref)]):
        assert directory(bad) == {"error": "denied"}
    assert directory(reads, service={"op": "inspect"}) == {"error": "denied"}
    assert "error" in directory([dict(op="skip")])
    assert view() == (at, scan)
    first, second = scan["bundles"]
    assert len(first) == 6 and len(second) == 2 and scan["asking"] == first
    assert len(set(first + second)) == 8
    assert change(first + second[:1])["error"] == "denied"
    assert change([first[0], second[0]])["error"] == "denied"
    assert change(first[:2], "skip")["error"] == "denied"
    ids = [r["id"] for r in scan["items"] if r["scope"] == "docker"]
    assert len(ids) == 2 and change(ids)["error"] == "denied"
    # Raw reports must have one row per (source, scope, role). Additional
    # replicas belong in the instance count, not in another identity row.
    rows.append(role("job-0", "duplicate"))
    assert call({"receipt": packet("3", now - 2)})["error"] == "denied"
    rows.pop()
    missing, = [r["id"] for r in scan["items"] if r["identity"] is None]
    assert change([missing])["error"] == "denied"
    assert change(first, "skip")["verified"] == 1
    assert directory(reads) == {"error": "stale"}
    print("OK · batched directory matches individual reads, rejects writes, mixed and stale requests")
    assert change(second)["error"] == "stale"
    at, scan = view()
    assert not any(i["object"] for i in scan["items"] if i["id"] in first)
    assert scan["bundles"] == [second] and scan["asking"] == second
    assert change(first)["error"] == "denied"
    assert change(second)["verified"] == 10
    at, scan = view()
    assert scan["bundles"] == [] and len(scan["asking"]) == 1
    assert all(r["object"] == r["id"] for r in scan["items"] if r["projects"])
    assert sum(r["skipped"] for r in scan["items"]) == 6
    assert sum(bool(r["projects"]) for r in scan["items"]) == 2
    # Identical role and scope, new instance. Preserve the old owner's choice
    # on the historic object only. The other service keeps its association.
    rows[6]["identity"] = "replacement"
    assert call({"receipt": packet("2", now - 1)})["changed"]
    at, scan = view()
    old, = [r for r in scan["items"] if not r["current"]]
    new, = [r for r in scan["items"] if r["identity"] == "replacement"]
    assert old["projects"] == [1] and old["receipt"] and old["id"] in second
    assert new["projects"] == [] and not new["receipt"] and new["id"] != old["id"]
    assert sum(bool(r["projects"]) and r["current"] for r in scan["items"]) == 1
    assert change([old["id"]])["error"] == "denied"
    print("OK · 6+2, repeated roles, standalone containers, skip, restart, replacement and history")


if __name__ == "__main__":
    if len(sys.argv) > 2:
        raise SystemExit("usage: bundles.py [web21-reader]")
    sys.path.insert(0, str(ROOT / "scripts"))
    previous = Path(sys.argv[1]).resolve(strict=True) if len(sys.argv) == 2 else None
    with tempfile.TemporaryDirectory() as work:
        run(Path(work), previous)
    if previous:
        print("OK · legacy seed migrated to a new file, owner actions and restart checks passed")
