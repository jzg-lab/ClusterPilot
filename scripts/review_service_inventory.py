"""Review one local inventory task. Read-only, outside the owner and assistant APIs."""
import argparse
from contextlib import closing
import json
import os
from pathlib import Path
import sqlite3
import subprocess

WORKER = Path(__file__).resolve().parents[1] / "pi/governance/curate.mjs"


def review(path, task):
    """Check both journals and the current record before preparing any brief."""
    with closing(sqlite3.connect(path.resolve(strict=True).as_uri()+"?mode=ro", uri=True)) as db:
        db.execute("BEGIN")
        stamp = db.execute("""SELECT review FROM cognition_task
            WHERE task=? AND actor='registry' AND state='"completed"' AND ended IS NOT NULL""", (task,)).fetchone()
        tools = db.execute("""SELECT event FROM cognition_trace WHERE task=? AND actor='registry'
            AND json_extract(event,'$.tool.name')='service_summary'""", (task,)).fetchall()
        if not stamp or len(tools) != 1:
            raise ValueError("expected one completed check")
        trace = json.loads(tools[0][0])["tool"]["result"]
        device = trace["device"]
        if trace["request"] != task:
            raise ValueError("wrong receipt")
        if trace.get("changed") is False:
            return dict(status="unchanged", candidates=[])
        key = {"attribute": [device, "自检清单"]}
        row = db.execute("""SELECT h.delta, f.body FROM cognition_history h
            JOIN cognition_fact f ON h.k=f.k WHERE h.task=? AND h.actor='registry' AND h.k=?""",
            (task, json.dumps(key, ensure_ascii=False, separators=(",", ":")))).fetchone()
        if not row or not stamp[0] or not any(f["key"] == key and f["verdict"] == "consistent"
                for f in json.loads(stamp[0])["review"]["findings"]):
            raise ValueError("unverified check")
        recorded = json.loads(row[0])["after"]
        summary = recorded["fact"]["value"]
        if (summary["request"] != task or summary["observed"] != trace["observed"]
                or summary["coverage"] != trace["coverage"] or summary["current"] != trace["count"]):
            raise ValueError("inconsistent journals")
        if recorded != json.loads(row[1]) or db.execute("SELECT 1 FROM service_check WHERE anchor=?", (task,)).fetchone():
            return dict(status="superseded", candidates=[])
        covered = {c["source"] for c in summary["coverage"] if c["ok"]}
        candidates = []
        unknown = 0
        # Check only the matching task's changed, linked records. A later
        # owner choice invalidates the old brief even without a new scan.
        for item, change, raw in db.execute("""SELECT d.item,d.change,d.body FROM service_delta d
            JOIN service_item i USING(device,item) WHERE d.task=? AND d.device=? AND d.body=i.body
            AND json_array_length(d.body,'$.projects')>0""", (task, device)):
            r = json.loads(raw)
            if r["source"] not in covered:
                unknown += 1
                continue
            if change == "absent" and not r["current"]:
                kind = "absent"
            elif r["current"] and r["state"] == "failed":
                kind = "reported_failure"
            else:
                continue
            projects = set(r["projects"])
            actual = {s for s, in db.execute("""SELECT e.source FROM graph_edge e
                       JOIN cognition_fact f ON f.k=json_object('link',e.id)
                       WHERE e.target=? AND e.kind=12 AND json_extract(f.body,'$.fact.until') IS NULL
                       AND (?=0 OR json_extract(f.body,'$.fact.kind.related')='使用')
                       AND NOT EXISTS(SELECT 1 FROM cognition_guard g WHERE g.id=e.id AND g.until IS NOT NULL)""",
                       (item, r["editable"]))}
            if r["object"] != item or not projects <= actual:
                raise ValueError("project relationship changed")
            candidates.append(dict(item=item, source=r["source"], change=kind, projects=len(projects)))
        return dict(status="reviewed", unknown=unknown, candidates=candidates)


def advise(path, task, item, port, model):
    def brief():
        matches = [r for r in review(path, task)["candidates"] if r["item"] == item]
        if len(matches) != 1:
            raise ValueError("no current item to review")
        return {"service_check": {k: matches[0][k] for k in ("source", "change", "projects")}}
    sample = brief()
    result = subprocess.run(["node", WORKER, str(port), model], env={"PATH": os.environ["PATH"]},
                            input=json.dumps(sample).encode(), capture_output=True, check=True, timeout=55)
    if len(result.stdout) > 8192 or brief() != sample:
        raise ValueError("invalid or stale advice")
    return json.loads(result.stdout)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("database", type=Path)
    parser.add_argument("task")
    parser.add_argument("--pi", nargs=3, metavar=("ITEM", "LOCAL_PORT", "MODEL"))
    args = parser.parse_args()
    if args.pi:
        output = advise(args.database, args.task, int(args.pi[0]), args.pi[1], args.pi[2])
    else:
        output = review(args.database, args.task)
    print(json.dumps(output, ensure_ascii=False))
