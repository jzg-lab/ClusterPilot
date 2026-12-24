"""Offline service catalog replay. Only the project registration is real."""
import argparse
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time
from types import SimpleNamespace
from unittest.mock import patch

from bundles import ROOT, WORK, READER, role

sys.path.insert(0, str(ROOT / "scripts"))
from migrate_service_inventory import migrate, encode, stage_release
from review_service_inventory import review

MEMBERS = json.loads((ROOT / "deploy/peer/inventory/members.json").read_text())
# Current / historic counts from the web24 audit. No production service rows.
SIZES = [(89, 6), (105, 1), (103, 3), (97, 0)]
CONFIG = "members.json"
DB = "services.sqlite"


def packet(i, rows, sequence, observed, missing=()):
    member = MEMBERS[i]
    coverage = [dict(source=s, count=sum(r["source"] == s for r in rows), ok=s not in missing)
                for s in member["sources"]]
    return dict(node=member["node"], request_id=f"{sequence*10+i:032x}",
                services=dict(profile=member["profile"], observed=observed, coverage=coverage, items=rows))


def sample(i, n):
    rows = [role(k, f"registered-{v}", "system", "systemd") for k, v in MEMBERS[i]["units"].items()]
    if i:
        rows += [role("web", "gallery-a"), role("worker", "gallery-a"),
                 role("web", "gallery-b", "second"), role("extra", "docker-id", "docker", "docker")]
    rows += [role(f"system-{j}.service", f"instance-{j}", "system", "systemd") for j in range(len(rows), n)]
    if i in (1, 2):
        rows[-1].update(state="failed", running=0)
    return rows


def seed(folder, reader, sizes=SIZES):
    folder.mkdir()
    timestamp = int(time.time())
    members = [dict(m, until=timestamp + 3600 if i != 3 else 0) for i, m in enumerate(MEMBERS[:len(sizes)])]
    (folder/CONFIG).write_text(encode(members))
    initial = [packet(i, sample(i, n+history), 1, timestamp-800) for i, (n, history) in enumerate(sizes)]
    reply = subprocess.run([reader, "--seed", folder/CONFIG, folder], cwd=WORK, check=True,
                           capture_output=True, input=encode(initial).encode(), timeout=40)
    assert len(reply.stdout.splitlines()) == len(sizes)
    with session(folder, reader) as call:
        for i, (n, history) in enumerate(sizes):
            if history:
                assert call(receipt=packet(i, sample(i, n), 2, int(time.time())-25))["changed"]


@contextmanager
def session(folder, reader=READER):
    with subprocess.Popen([reader, "--fleet", folder/CONFIG, folder], cwd=WORK, text=True,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
        def call(owner=None, **data):
            proc.stdin.write(encode(data or {"owner": owner}) + "\n")
            proc.stdin.flush()
            return json.loads(proc.stdout.readline())
        try:
            yield call
        finally:
            proc.stdin.close()
            assert proc.wait(timeout=6) == 0


def measure(folder, reader=READER):
    with session(folder, reader) as call:
        state = call("workspace")
        at = state["at"]
        sizes = {"workspace": len(encode(state).encode())}
        reports = {}
        for scan in state["inventories"]:
            if reader == READER:
                assert "items" not in scan and "bundles" not in scan
                details = call(dict(inventory=dict(id=scan["device"], at=at)))
                assert details.pop("at") == at and details["request"] == scan["request"]
                if scan["node"] == "B":
                    sizes["B_detail"] = len(encode(dict(details, at=at)).encode())
                scan.update(details)
            for row in scan["items"]:
                if reader == READER:
                    assert row["object"] in (None, row["id"])
                    if row.pop("object") is None:
                        assert not row["projects"]
            reports[scan["node"]] = {k: scan.get(k) for k in ("items", "added", "asking", "bundles",
                                                               "coverage", "device", "request", "last_request", "observed")}
        projection = {}
        for depth in (1, 4):
            view = call(dict(project=dict(focus=dict(id=1, at=at), depth=depth, folded=[],
                                          budget=dict(scans=4096, output=512))))["scene"]["view"]
            names = {n["name"] for n in view["nodes"]}
            assert not view["truncated"] and "认知引擎" in names and ("SQLite" in names) == (depth == 4)
            projection[depth] = len(view["nodes"])
            if depth == 4:
                sizes["four_hop_view"] = len(encode(view).encode())
        links = sum(d["fact"]["type"] == "link" for d in view["facts"])
        assert sum(row["current"] for r in reports.values() for row in r["items"]) == 394
        assert sum(len(r["items"]) for r in reports.values()) == 404
        return at, reports, dict(nodes=projection, links=links, json_bytes=sizes)


def action(call, node, op, **params):
    state = call("workspace")
    scan, = [s for s in state["inventories"] if s["node"] == node]
    args = dict(op=op, at=state["at"], request=scan["request"], services=scan["asking"],
                device=scan["device"], projects=[])
    return call({"service": {**args, **params}})


def copy(old, new):
    new.mkdir()
    source, target = old/DB, new/DB
    (new/CONFIG).write_bytes((old/CONFIG).read_bytes())
    original = hashlib.sha256(source.read_bytes()).digest()
    stats = migrate(source, target)
    assert target.stat().st_mode & 0o777 == 0o600
    assert original == hashlib.sha256(source.read_bytes()).digest()
    with sqlite3.connect(target) as db:
        db.execute("ATTACH ? AS previous", (source.as_uri()+"?mode=ro",))
        for table in ("cognition_history", "cognition_trace", "cognition_task", "cognition_policy", "service_check"):
            assert not db.execute(f"SELECT * FROM previous.{table} EXCEPT SELECT * FROM main.{table}").fetchone()
        assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
    for src, dst in [(source, target), (target, new/"again.sqlite")]:
        try:
            migrate(src, dst)
            raise AssertionError("migration must not overwrite or run twice")
        except ValueError:
            pass
    assert not (new/"again.sqlite").exists()
    return stats


def check_actions(folder, stale):
    with session(folder) as call:
        at = call("workspace")["at"]
        assert call(dict(inventory=dict(id=31, at=stale))) == {"error": "stale"}
        assert action(call, "D", "inspect", services=[]) == {"error": "denied"}
        assert call(dict(inventory=dict(id=21, at=at))) == {"error": "denied"}
        def read(device=31, **filters):
            result = call(dict(catalog=dict(at=at, device=device, op="list", **filters)))
            assert not set(("identity", "receipt", "editable")) & {k for row in result.get("services", []) for k in row}
            return result
        assert read(role="web")["match"] == "multiple"
        assert read(scope="missing")["match"] == "not_in_sample"
        assert read(role=None)["error"] == "invalid_request"
        assert read(device=4294967295, source="compose")["match"] == "unknown"
        assert read(device=33, role="clusterpilot-relay.service")["services"][0]["projects"][0]["id"] == 1
        before = read(scope="gallery", role="web")
        assert before["match"] == "one" and not before["services"][0]["project_confirmed"]
        assert read(role="system-104.service")["services"][0]["state"] == "failed"
        assert read(history=True)["total"] == 1
        first = read()
        assert len(first["services"]) == first["next"] == 12 and first["total"] == 105
        assert set(r["id"] for r in read(start=12)["services"]).isdisjoint(r["id"] for r in first["services"])
        decision = action(call, "B", "assign", new_project="相册", projects=[1])
        assert decision["checked"] == decision["verified"] == 15
        assert read()["error"] == "stale"
        at = call("workspace")["at"]
        owned = read(scope="gallery", role="web")["services"][0]
        assert owned["object"] == before["services"][0]["id"] and {p["id"] for p in owned["projects"]} == {1, 1001}
        assert not read(scope="second", role="web")["services"][0]["project_confirmed"]
        rows = sample(1, 105)
        t = int(time.time())-10
        repeated = call(receipt=packet(1, rows[::-1], 3, t))
        assert not repeated["changed"] and review(folder/DB, repeated["task"])["status"] == "unchanged"
        assert at == call("workspace")["at"]
        filtered = [r for r in rows if r["source"] != "compose"]
        partial = call(receipt=packet(1, filtered, 4, t+1, ["compose"]))
        assert not partial["complete"]
        assert review(folder/DB, partial["task"]) == dict(status="reviewed", unknown=2, candidates=[])
        at = call("workspace")["at"]
        assert read(source="compose", role="web")["match"] == "unknown"
        assert read(source="systemd", role="missing.service")["match"] == "not_in_sample"
        assert read(id=owned["id"], history=True)["services"][0]["project_confirmed"]
        assert call(receipt=packet(1, rows, 5, t+2))["complete"]
        assert review(folder/DB, partial["task"])["status"] == "superseded"
        at = call("workspace")["at"]
        assert read(id=owned["id"])["services"][0]["project_confirmed"]
        # One source times out again. Its next complete response returns all
        # but one of the old identities. Only that one needs a project check.
        missed = call(receipt=packet(1, filtered, 6, t+3, ["compose"]))
        assert review(folder/DB, missed["task"]) == dict(status="reviewed", unknown=2, candidates=[])
        rows[2]["identity"] = "replacement"
        swap = call(receipt=packet(1, rows, 7, t+4))
        assert swap["changed"]
        assert review(folder/DB, swap["task"])["candidates"] == [
            dict(item=owned["id"], source="compose", change="absent", projects=2)]
        at = call("workspace")["at"]
        assert read(id=owned["id"])["match"] == "not_in_sample"
        assert not read(scope="gallery", role="web")["services"][0]["project_confirmed"]
        assert read(id=owned["id"], history=True)["services"][0] == dict(owned, current=False)
    with sqlite3.connect(folder/DB) as db:
        assert db.execute("SELECT count(*) FROM graph_node").fetchone() == (20,)
        counts = dict(db.execute("SELECT change,count(*) FROM service_delta GROUP BY change"))
        assert counts == {"choice": 2, "import": 404, "new": 1, "uncovered": 6, "absent": 1, "returned": 5}
        db.execute("""UPDATE cognition_trace SET event=json_set(event,'$.tool.result.count',0)
                      WHERE task=? AND json_extract(event,'$.tool.name')='service_summary'""", (swap["task"],))
        db.commit()
        try:
            review(folder/DB, swap["task"])
            raise AssertionError("inconsistent journals must stop the review")
        except ValueError as err:
            assert str(err) == "inconsistent journals"
        return counts


def stress(folder):
    seed(folder, READER, [(512, 0)])
    with session(folder) as call:
        at = call("workspace")["at"]
        rows, start, pages = [], 0, 0
        while start is not None:
            data = call(dict(catalog=dict(at=at, device=4294967295, op="list", start=start)))
            assert len(data["services"]) <= 12 and data["total"] == 512
            rows.extend(s["id"] for s in data["services"])
            start = data["next"]
            pages += 1
        assert len(set(rows)) == len(rows) == 512
        t = int(time.time())-10
        assert call(receipt=packet(0, sample(0, 513), 2, t))["error"] == "denied"
        assert call("workspace")["at"] == at
        for index in range(1, 5):
            rows = [role(f"worker-{index}-{j}.service", f"job-{j}", "system", "systemd") for j in range(512)]
            answer = call(receipt=packet(0, rows, index+2, t+index))
            if index < 4:
                assert answer["changed"]
                at = call("workspace")["at"]
            else:
                assert "error" in answer and call("workspace")["at"] == at
    with sqlite3.connect(folder/DB) as db:
        assert db.execute("SELECT count(*) FROM service_item").fetchone() == (2048,)
        assert db.execute("SELECT count(*) FROM graph_node").fetchone() == (17,)
    return dict(current=512, pages=pages, retained=2048, overflow="rejected", nodes=17)


def interrupted_source(root, reader):
    old, new = root/"interrupted", root/"resumed"
    seed(old, reader, [(2, 0), (7, 0)])
    rows, t = sample(1, 7), int(time.time()) - 10
    with session(old, reader) as call:
        b, = [s for s in call("workspace")["inventories"] if s["node"] == "B"]
        worker, = [r["id"] for r in b["items"] if r["role"] == "worker"]
        assert action(call, "B", "assign", projects=[1])["verified"] > 0
        # The first role was already missing before the source went offline.
        rows.pop(2)
        assert call(receipt=packet(1, rows, 2, t))["complete"]
        rows = [r for r in rows if r["source"] != "compose"]
        assert not call(receipt=packet(1, rows, 3, t+1, ["compose"]))["complete"]
    copy(old, new)
    with session(new) as call:
        resumed = call(receipt=packet(1, rows, 4, t+2))
        assert resumed["complete"]
        checked = review(new/DB, resumed["task"])
        assert checked["candidates"] == [dict(item=worker, source="compose", change="absent", projects=1)]
        return checked


def release_copy(root, reader):
    old, new = root/"inventory-21", root/"inventory-26"
    seed(old, reader)
    (old/"schedule.json").write_text('{"devices":{"A":{"last":{"outcome":"unchanged"}}}}')
    prior, site = root/"web24", root/"web26"
    for package, binary in [(prior, reader), (site, READER)]:
        package.mkdir()
        (package/"clusterpilot-services").symlink_to(binary)
        (package/"enrollment.json").write_bytes((old/CONFIG).read_bytes())
    policy = SimpleNamespace(parent=root, stat=lambda: SimpleNamespace(st_uid=1, st_gid=1))
    run = subprocess.run
    def local(*args, **opts):
        assert opts.pop("user") == opts.pop("group") == 1 and opts.pop("extra_groups") == []
        return run(*args, **opts)
    # No privileged operation in this replay. Exercise both readers as the test user.
    with patch("subprocess.run", local), patch("os.chown"), patch("builtins.print"):
        stage_release(prior, site, WORK, policy, False)
        assert not new.exists()
        stage_release(prior, site, WORK, policy, True)
        assert (old/"schedule.json").read_bytes() == (new/"schedule.json").read_bytes()
        try:
            stage_release(prior, site, WORK, policy, True)
            raise AssertionError("repeat must not replace an installed copy")
        except ValueError:
            pass


def replay(root, reader):
    release_copy(root, reader)
    old, migrated, fresh = root/"old", root/"migrated", root/"fresh"
    seed(old, reader)
    before, legacy, baseline = measure(old, reader)
    converted = copy(old, migrated)
    after, imported, metrics = measure(migrated)
    assert before["workspace"] != after["workspace"] and before["revision"]+1 == after["revision"]
    assert legacy == imported, "all rows, coverage, decisions and receipts must survive"
    assert baseline["nodes"] == {1: 9, 4: 416} and metrics["nodes"] == {1: 9, 4: 17}
    seed(fresh, READER)
    _, new, current = measure(fresh)
    assert all(new[k]["items"] == legacy[k]["items"] for k in new)
    assert current["nodes"] == metrics["nodes"] and current["links"] == metrics["links"]
    changes = check_actions(migrated, before)
    assert measure(old, reader)[:2] == (before, legacy), "rollback uses original"
    with session(old, reader) as call:
        assert action(call, "B", "skip")["verified"] == 2
        assert action(call, "C", "assign", new_project="新相册", projects=[1])["verified"] > 0
        assert not call(receipt=packet(2, sample(2, 103), 3, int(time.time())-1))["changed"]
    # A separately managed property must protect an otherwise automatic leaf.
    with sqlite3.connect(old/DB) as db:
        obj = legacy["B"]["items"][-1]["id"]
        key = encode({"wiki": obj})
        doc = dict(fact=dict(type="wiki", object=obj, text="独立备注"), revision=1, observed=1, evidence="fixture")
        db.execute("INSERT INTO cognition_fact VALUES(?,?,?,?)", (key, "wiki", obj, encode(doc)))
    _, chosen, _ = measure(old, reader)
    protected = root/"protected"
    kept = copy(old, protected)
    assert kept["retained"] == 8
    assert measure(protected)[1] == chosen
    with sqlite3.connect(protected/DB) as db:
        assert db.execute("SELECT count(*) FROM cognition_fact WHERE k=?", (key,)).fetchone() == (1,)
        assert db.execute("SELECT count(*) FROM service_item WHERE json_extract(body,'$.skipped') AND json_extract(body,'$.object') IS NULL").fetchone() == (2,)
    return dict(baseline=baseline, migrated=metrics, fresh=current, comparison=converted, with_choices=kept,
                subsequent_changes=changes, resumed_source=interrupted_source(root, reader), stress=stress(root/"stress"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", type=Path, help="trusted reader built at 774d3667")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        print(json.dumps(replay(Path(folder).resolve(), args.previous.resolve(strict=True)), ensure_ascii=False, indent=2))
