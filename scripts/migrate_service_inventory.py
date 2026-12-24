"""Copy a stopped, trusted fleet catalog to a NEW SQLite file. Never import live packets."""
import argparse
import json
import os
from pathlib import Path
import secrets
import sqlite3
import subprocess
import tempfile
import time

SCHEMA = Path(__file__).resolve().parents[1] / "node-rs/src/service_inventory/records.sql"


def require(condition, reason="unexpected service workspace"):
    if not condition:
        raise ValueError(reason)


def encode(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def convert(db):
    # A new workspace invalidates references issued against the old topology.
    # Keep all previous tasks, receipts and revisions for audit.
    require(db.execute("PRAGMA integrity_check").fetchone() == ("ok",))
    require(db.execute("SELECT format FROM cognition_workspace WHERE id=1").fetchone() == (1,))
    require(not db.execute("SELECT 1 FROM cognition_task WHERE ended IS NULL").fetchone(),
            "finish active tasks before copying")
    require(not db.execute("SELECT 1 FROM sqlite_master WHERE name='service_item'").fetchone(),
            "already converted")
    db.executescript(SCHEMA.read_text())
    db.execute("PRAGMA foreign_keys=ON")
    at, task = int(time.time()), secrets.token_hex(16)
    revision = db.execute("SELECT revision FROM graph_state WHERE id=1").fetchone()[0]+1
    evidence = "离线清单分离 · 保留原始记录与已确认关系"
    docs = {key: json.loads(raw) for key, raw in db.execute("SELECT k,body FROM cognition_fact")}
    generated = {k: (s, r) for k, s, r in db.execute("SELECT k,origin,revision FROM cognition_generated")}
    devices = [d["fact"]["object"] for d in docs.values() if d["fact"].get("field") == "服务起点"]
    require(1 <= len(devices) <= 16)
    keys, removed, seen = [], set(), set()

    def attr(i, name):
        return encode({"attribute": [i, name]})

    def value(i, name):
        return docs[attr(i, name)]["fact"]["value"]

    def replace(key, new=None):
        before = docs[key]
        db.execute("INSERT INTO cognition_history VALUES(?,?,?,?,?,?)",
                   (revision, task, "registry", at, key, encode(dict(before=before, after=new))))
        keys.append(json.loads(key))
        # Never let a stale reading or pending correction resurrect an old row.
        for table in ("cognition_generated", "cognition_readings", "cognition_observation"):
            db.execute(f"DELETE FROM {table} WHERE k=?", (key,))
        require(not db.execute("SELECT 1 FROM cognition_dispute WHERE k=?", (key,)).fetchone(),
                "resolve disputed facts before migration")
        fact = before["fact"]
        if fact["type"] == "attribute":
            owner = fact["object"]
            for sig, in list(db.execute("SELECT signature FROM cognition_support WHERE object=?", (owner,))):
                if json.loads(sig)[0] != fact["field"]:
                    continue
                require(not db.execute("SELECT 1 FROM cognition_topics WHERE signature=? AND concept IS NOT NULL",
                                       (sig,)).fetchone(), "review an existing concept before migration")
                db.execute("DELETE FROM cognition_support WHERE signature=? AND object=?", (sig, owner))
                db.execute("""DELETE FROM cognition_topics WHERE signature=?
                              AND NOT EXISTS(SELECT 1 FROM cognition_support WHERE signature=?)""", (sig, sig))
        if new is None:
            db.execute("DELETE FROM cognition_fact WHERE k=?", (key,))
        else:
            db.execute("UPDATE cognition_fact SET body=? WHERE k=?", (encode(new), key))

    for device in devices:
        first = value(device, "服务起点")
        source, _, bound, slot, _, sources = value(device, "绑定来源")
        require((bound, slot) == (device, first))
        known = {i: (role, identity) for ((role, identity), (i, _)) in value(device, "自检映射")}
        origin = "registry/"+source

        def automatic(k):
            return k in docs and generated.get(k) == (origin, docs[k]["revision"])

        header, last = attr(device, "自检清单"), attr(device, "本次观察")
        require(automatic(header) and automatic(last))
        request, observed, coverage, ids = value(device, "自检清单")
        current, added = value(device, "本次观察")
        require(len(ids) <= 2048 and ids[:len(current)] == current and set(added) <= set(current))
        require(len(current) <= 512 and len(coverage) == len(sources)
                and sorted(c["source"] for c in coverage) == sorted(sources) and any(c["ok"] for c in coverage))
        # Resume only records seen the last time this source actually responded.
        pending = {}
        for c in coverage:
            if c["ok"]:
                continue
            previous = db.execute("""SELECT json_extract(delta, '$.after.fact.value[0]')
                FROM cognition_history WHERE k=? AND revision<=(
                    SELECT max(h.revision) FROM cognition_history h,
                         json_each(h.delta,'$.after.fact.value[2]') s
                    WHERE h.k=? AND json_extract(s.value,'$.source')=? AND json_extract(s.value,'$.ok'))
                ORDER BY revision DESC LIMIT 1""", (last, header, c["source"])).fetchone()
            require(previous, "missing prior service coverage")
            pending[c["source"]] = set(json.loads(previous[0]))
        counts = {name: 0 for name in sources}
        for pos, i in enumerate(ids):
            require(i not in seen)
            seen.add(i)
            allocated = first <= i < first+20480 and (i-first) % 10 == 0
            info, choice = attr(i, "服务摘要"), attr(i, "用途确认")
            require(automatic(info))
            _, reading = value(i, "服务摘要")
            if i in current:
                counts[reading["source"]] += 1
            require(allocated or (reading["source"] == "systemd" and
                    known.get(i) == (reading["role"], reading.get("identity"))))
            obj, layer, link = encode({"object": i}), encode({"layer": [i, "services"]}), encode({"link": i+1})
            require(docs[obj]["fact"]["class"] == {"entity": "service"})
            projects, receipt, skipped, answered = (value(i, "用途确认") if choice in docs else
                                                     ([] if allocated else [1], None, False, 0))
            edges = list(db.execute("SELECT id,source,kind,target FROM graph_edge WHERE source=? OR target=?", (i, i)))
            require(any(s == i and t == device and kind == 4 for _, s, kind, t in edges))
            for project in projects:
                require(any(s == project and t == i and kind == 12 and
                            (not allocated or docs[encode({"link": edge})]["fact"]["kind"] == {"related": "使用"})
                            for edge, s, kind, t in edges), "missing confirmed link")
            # A solitary skip is not a project decision. Removing a previously
            # confirmed link, even with the same final fields, keeps the object.
            expected = {obj, layer, link, info}
            if skipped and receipt:
                trace = db.execute("""SELECT event FROM cognition_trace WHERE task=? AND actor='owner'
                                      AND json_extract(event,'$.tool.name')='owner_choice'""", (receipt,)).fetchone()
                action = json.loads(trace[0])["tool"]["result"] if trace else {}
                if (action.get("op") == "skip" and action.get("device") == device and i in action["services"]
                        and db.execute("SELECT count(*) FROM cognition_history WHERE k=?", (choice,)).fetchone() == (1,)):
                    expected.add(choice)
            # Compact only exact registry-owned leaf shapes. A custom property,
            # extra edge, agreement or owner decision keeps its original identity.
            leaf = (allocated and not projects
                    and edges == [(i+1, i, 4, device)] and all(map(automatic, (obj, layer, link)))
                    and docs[link]["fact"] == dict(type="link", id=i+1, source=i, kind="hosted_on",
                                                   target=device, until=None)
                    and not docs[obj]["fact"].get("aliases")
                    and {k for k, in db.execute("SELECT k FROM cognition_fact WHERE owner=?", (i,))} == expected
                    and not db.execute("SELECT 1 FROM cognition_party WHERE object=?", (i,)).fetchone()
                    and not db.execute("SELECT 1 FROM cognition_category WHERE object=?", (i,)).fetchone()
                    and not db.execute("SELECT 1 FROM cognition_coverage WHERE node=?", (i,)).fetchone()
                    and not db.execute("SELECT 1 FROM cognition_guard WHERE id=?", (i+1,)).fetchone())
            item = dict(reading, id=i, object=None if leaf else i, current=i in current,
                        editable=allocated and reading.get("identity") is not None, projects=projects,
                        receipt=receipt, skipped=skipped)
            if i in pending.get(reading["source"], ()):
                item["awaiting_source"] = True
            db.execute("INSERT INTO service_item VALUES(?,?,?,?,?,?)",
                       (device, i, pos, i in added, answered, encode(item)))
            db.execute("INSERT INTO service_delta VALUES(?,?,?,?,?)", (task, device, i, "import", encode(item)))
            replace(info)
            if leaf:
                removed.add(i)
                if choice in expected:
                    replace(choice)
                for k in (link, layer, obj):
                    replace(k)
                db.execute("DELETE FROM graph_edge WHERE id=?", (i+1,))
                db.execute("DELETE FROM graph_dirty WHERE node=?", (i,))
                db.execute("DELETE FROM graph_node WHERE id=?", (i,))
                for table in ("cognition_registered", "cognition_identity", "cognition_placement"):
                    db.execute(f"DELETE FROM {table} WHERE object=?", (i,))
                require(not db.execute("SELECT 1 FROM cognition_support WHERE object=?", (i,)).fetchone())
        require(all(c["count"] == counts[c["source"]] and (c["ok"] or not c["count"]) for c in coverage))
        replace(last)
        summary = dict(request=request, observed=observed, coverage=coverage, current=len(current), total=len(ids))
        replace(header, dict(revision=revision, observed=at, evidence=evidence,
                             fact=dict(docs[header]["fact"], value=summary)))
    db.execute("DELETE FROM graph_cache")
    db.execute("DELETE FROM graph_dirty")
    db.execute("UPDATE graph_state SET revision=? WHERE id=1", (revision,))
    db.execute("UPDATE cognition_workspace SET token=? WHERE id=1", (secrets.token_hex(16),))
    result = dict(devices=len(devices), records=len(seen), compacted=len(removed), retained=len(seen)-len(removed))
    db.execute("""INSERT INTO cognition_task(task,actor,policy,started,ended,state)
                  SELECT ?,subject,version,?,?,? FROM cognition_policy WHERE subject='registry'""",
               (task, at, at, encode("completed")))
    for event in (dict(tool=dict(name="service_migration", result=result)),
                  dict(commit=dict(evidence=evidence, confirmed=False, keys=keys))):
        db.execute("INSERT INTO cognition_trace(task,actor,revision,at,event) VALUES(?,?,?,?,?)",
                   (task, "registry", revision, at, encode(event)))
    require(not db.execute("PRAGMA foreign_key_check").fetchall())
    require(db.execute("PRAGMA integrity_check").fetchone() == ("ok",))
    db.commit()
    return result


def migrate(source, target):
    require(source.is_file() and not source.is_symlink() and not os.path.lexists(target),
            "use an existing source and a new destination")
    with tempfile.TemporaryDirectory(dir=target.parent) as folder:
        temp = Path(folder) / "services.sqlite"
        temp.touch(mode=0o600, exist_ok=False)
        old = sqlite3.connect(source.absolute().as_uri()+"?mode=ro", uri=True)
        new = sqlite3.connect(temp)
        try:
            old.backup(new)
            result = convert(new)
        finally:
            old.close()
            new.close()
        # No overwrite even if another operator created the destination meanwhile.
        os.link(temp, target)
    return result


def compare_readers(previous, web, graph, old, new, identity):
    """Run the real readers on disposable copies. Return counts, never service names."""
    def read(site, folder, payload):
        result = subprocess.run([site / "clusterpilot-services", "--fleet", site / "enrollment.json", folder],
                                input="".join(encode({"owner": body})+"\n" for body in payload).encode(),
                                user=identity.st_uid, group=identity.st_gid, extra_groups=[], umask=0o077,
                                cwd=graph, env={}, timeout=45, capture_output=True, check=True)
        rows = [json.loads(line) for line in result.stdout.splitlines()]
        require(len(rows) == len(payload) and all("error" not in r for r in rows), "reader failed")
        return rows

    before, = read(previous, old, ["workspace"])
    after, = read(web, new, ["workspace"])
    require(before["at"]["workspace"] != after["at"]["workspace"]
            and before["at"]["revision"]+1 == after["at"]["revision"])
    scans = after["inventories"]
    require(len(scans) == len(before["inventories"]) == 4 and {r["node"] for r in scans} == set("ABCD"))
    details = read(web, new, [{"inventory": {"id": s["device"], "at": after["at"]}} for s in scans])
    counts = {}
    for prior, summary, detail in zip(before["inventories"], scans, details):
        require(summary["device"] == detail["device"] and detail["at"] == after["at"]
                and summary["request"] == detail["request"])
        for row in detail["items"]:
            require(row.pop("object") in (None, row["id"]))
            row.pop("awaiting_source", None)
        require(prior["fixture"] is False and summary["live"] is True)
        current = {"fixture": False, **summary, **detail}
        require(all(prior.get(k) == current.get(k) for k in prior), "inventory or grant mismatch")
        require(summary["current"] == sum(r["current"] for r in prior["items"])
                and summary["history"] == len(prior["items"])-summary["current"])
        counts[summary["node"]] = [summary["current"], summary["history"],
                                   sum(bool(r["projects"]) for r in prior["items"])]
    return counts


def stage_release(previous, web, graph, policy, install):
    """Rehearse on a consistent backup, then repeat after the gateway has stopped."""
    from contextlib import closing
    identity = policy.stat()
    source, target = policy.parent / "inventory-21", policy.parent / "inventory-26"
    require(identity.st_uid == identity.st_gid != 0 and not os.path.lexists(target)
            and source.stat().st_dev == web.parent.stat().st_dev)
    plan = (source / "schedule.json").read_bytes()
    require(not any((d.get("last") or {}).get("outcome") == "started"
                    for d in json.loads(plan)["devices"].values()), "wait for current inventory task")
    with tempfile.TemporaryDirectory(dir=web.parent) as temp:
        root = Path(temp)
        old, new = root / "old", root / "new"
        old.mkdir(mode=0o700)
        new.mkdir(mode=0o700)
        original = source / "services.sqlite"
        with closing(sqlite3.connect(original.as_uri()+"?mode=ro", uri=True)) as src, \
                closing(sqlite3.connect(old / "services.sqlite")) as dst:
            src.backup(dst)
        stats = migrate(old / "services.sqlite", new / "services.sqlite")
        (new / "schedule.json").write_bytes(plan)
        for path in (old / "services.sqlite", new / "services.sqlite", new / "schedule.json", old, new):
            path.chmod(0o700 if path.is_dir() else 0o600)
            os.chown(path, identity.st_uid, identity.st_gid)
        # The parent stays root-owned. Only the two isolated readers need traversal.
        root.chmod(0o711)
        counts = compare_readers(previous, web, graph, old, new, identity)
        require(sum(cur+hist for cur, hist, _ in counts.values()) == stats["records"])
        require((source / "schedule.json").read_bytes() == plan, "schedule changed")
        if install:
            require(not os.path.lexists(target))
            new.rename(target)
        print("inventory copy" if install else "inventory rehearsal", stats, counts)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("target", type=Path)
    args = parser.parse_args()
    print(json.dumps(migrate(args.source, args.target)))
