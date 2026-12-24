"""Offline checks for the first real checkout. No live services or grants."""
import collections
import csv
from datetime import datetime
import hashlib
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent / "first"


def load(name):
    return json.loads((HERE / name).read_text(encoding="utf8"))


def check(condition, problem):
    if not condition:
        raise ValueError(problem)


def verify_read(record, expected):
    entry = record["entry"]
    check(entry["state"] == "completed", "incomplete read")
    check(len(record["verified"]) == 1, "expected one target receipt")
    receipt = record["verified"][0]
    tools = [a["event"]["tool"] for a in record["log"]["actions"] if "tool" in a["event"]]
    sent, = [t["result"] for t in tools if t["name"] == "dispatch"]
    result, = [t["result"] for t in tools if t["name"] == "read_copy"]
    check(receipt["task"] == entry["task"] and receipt["actor"] == entry["actor"], "task mismatch")
    check(sent["request"] == receipt["request"] == result["request"], "request mismatch")
    check(sent["copy"] == receipt["registration"]["replica"] == 101, "wrong copy")
    check(sent["mode"] == receipt["role"] == result["role"] == "selected", "wrong role")
    check(receipt["branch"] == result["branch"] == "main", "wrong branch")
    check(receipt["commit"] == result["commit"] == expected, "wrong revision")
    check(result["verified"] and not record["log"]["operations"], "invalid read-only task")
    return receipt["request"]


def verify_release(folder, checksum, counts, manifest="SHA256SUMS"):
    path = HERE.parent / folder
    raw = (path / manifest).read_bytes()
    check(hashlib.sha256(raw).hexdigest() == checksum, "release manifest changed")
    files = {name: digest for digest, name in (line.split("  ") for line in raw.decode().splitlines())}
    project = (path / "project.json").read_bytes()
    check(len(files) == 13 and files["project.json"] == hashlib.sha256(project).hexdigest(), "project changed")
    facts = json.loads(project)
    objects = {f["id"] for f in facts if f["type"] == "object"}
    edges = [f for f in facts if f["type"] == "link"]
    direct = {1} | {e["target"] for e in edges if e["source"] == 1}
    observed = (len(objects), len(edges), sum(f["type"] == "level" for f in facts), len(direct))
    check(observed == counts, "unexpected published graph")
    seen = direct
    for _ in range(3):
        seen = seen | {e["target"] for e in edges if e["source"] in seen} | {
            e["source"] for e in edges if e["target"] in seen}
    check(seen == objects, "incomplete four-hop view")
    print(f"OK · {folder}/{manifest}, {len(objects)} objects, {len(edges)} links, "
          f"{counts[2]} levels, {len(direct)}/{len(seen)} objects at depths 1/4")
    return files


def verify_catalog(folder):
    scale = json.loads((folder / "catalog-scale.json").read_text())
    check(scale["comparison"] == dict(devices=4, records=404, compacted=399, retained=5)
          and scale["with_choices"]["retained"] == 8, "unexpected inventory conversion")
    for label, nodes, edges in (("baseline", 416, 423), ("migrated", 17, 24), ("fresh", 17, 24)):
        check(scale[label]["nodes"] == {"1": 9, "4": nodes} and scale[label]["links"] == edges,
              "scope of project projection changed")
    check(scale["resumed_source"]["candidates"] ==
          [dict(item=40010, source="compose", change="absent", projects=1)], "lost interrupted check")
    nav = json.loads((folder / "catalog-navigation.json").read_text())
    for stage in ("serial", "concurrent", "with_details"):
        check(len(nav[stage]) == 3 and all(row["latency"] == 70 for row in nav[stage]), "navigation conditions")
    for row in nav["with_details"]:
        timings = {r["action"]: r for r in row["result"]}
        check(timings["host_ready"]["requests"] == 1 and timings["host_ready"]["ms"] >= timings["host"]["ms"],
              "host card and service list need separate timings")
    print("OK · isolated catalog, 404 records and nine navigation trials")


def verify_inventory(previous):
    """Check release identities and the redacted owner observations off-line."""
    folder = HERE.parent / "discovery"
    verify_catalog(folder)

    def manifest(name, digest):
        raw = (folder / ("SHA256SUMS." + name)).read_bytes()
        check(hashlib.sha256(raw).hexdigest() == digest, name + " package manifest changed")
        return {name: value for value, name in (line.split("  ") for line in raw.decode().splitlines())}

    site = manifest("web21", "706135aa35e2c960806afd046841064af456949bf678162f74b39028e0bd526e")
    agent = manifest("inventory21", "3c18c151d5b3cf34090c7a3fb4cc104809bdf3f53c43699f076faa0a37f83898")
    check(set(site) == set(previous) | {"clusterpilot-services", "members.json", "inventory_release.py"}
          and site["project.json"] == previous["project.json"]
          and site["exit-catalog.json"] == previous["exit-catalog.json"]
          and site["members.json"] == agent["members.json"], "web21 inputs differ")

    organized = manifest("web22", "3eb94f760757e9beed167201622d4c69dd2a1bc474ea1b87d092304d89007480")
    changed = {name for name, value in site.items() if organized.get(name) != value}
    check(set(organized) == set(site) and changed == {
        "clusterpilot-services", "link_gateway.py", "current_receipts.py",
        "public/static/cognition.js", "public/static/cognition.css"}, "web22 unexpected package change")
    print("OK · web22 preserved gateway, original projection, inventory inputs and management site")
    retry = manifest("web23", "3649421c550cf432db19aad33dc3949f9f8f4fa1734bd07ee088ea42d08ee336")
    check(set(organized) == set(retry) and {k for k in retry if retry[k] != organized[k]}
          == {"link_gateway.py", "current_receipts.py"}, "web23 must reuse the tested site")
    print("OK · web23 differs from web22 only in the two release tools")
    navigation = manifest("web24", "d1bc96edff673bb371a24a21436a6b42b42ed3564830c3d7112aa17144067de5")
    check(set(navigation) == set(organized) | {"public/static/terrain.bin"}
          and {k for k, v in organized.items() if navigation[k] != v} == {
              "link_gateway.py", "current_receipts.py", "clusterpilot-services", "clusterpilot-web",
              "public/static/scene.js", "public/static/cognition.js", "public/static/cognition.css"},
          "web24 unexpected package change")
    profile = json.loads((folder / "navigation.json").read_text(encoding="utf-8"))
    for version, expected in [("baseline", [19, 4, 4, 0]), ("web24", [5, 0, 0, 0])]:
        check(len(profile[version]) == 3, "navigation trial count")
        for trial in profile[version]:
            events = trial["result"]
            check(trial["latency"] == 70 and [e["action"] for e in events] ==
                  ["open", "digital", "host", "earth"] + ["turn"] * 4, "navigation trial sequence")
            check([e["requests"] for e in events] == expected + [0] * 4, "navigation API reads")
    landing = profile["landing"]
    check([r["name"] for r in landing] == ["北京", "东京", "土耳其", "香港"]
          and all(r["offset"] == 0 and r["positions"] > 1 and r["error"] < .005 and
                  r["selected"] and r["sharp"] for r in landing), "globe landing or resolution")
    print("OK · web24 four centered racks, three navigation trials, original inventory inputs")
    preview = manifest("web25", "3cc53ae227c630031c103b06665d79edf61a848a57388cfda8d2468ac8e93e31")
    check(set(preview) == set(navigation) and {k for k, v in navigation.items() if preview[k] != v}
          == {"public/static/cognition.js", "public/static/scene.js", "link_gateway.py", "current_receipts.py"},
          "web25 unexpected package change")
    bandwidth = json.loads((folder / "bandwidth.json").read_text(encoding="utf-8"))
    check((bandwidth["latencyMs"], bandwidth["bytesPerSecond"]) == (150, 375000), "throttle settings")
    for version in ("web24", "preview", "repeat"):
        check(len(bandwidth[version]) == 3, "bandwidth trial count")
        for trial in bandwidth[version]:
            check(trial["api"] == 5 and trial["terrain"] == 1460162
                  and 0 < trial["directory"] <= trial["earth"] <= trial["full"]
                  and (trial["earth"] < trial["full"]) == (version != "web24"), "terrain arrival order")
    for phase in ("previewLanding", "fullLanding"):
        check([r["name"] for r in bandwidth[phase]] == [r["name"] for r in landing]
              and all(r["offset"] == 0 and r["positions"] > 1 and r["error"] < .005 and
                      r["selected"] and r["sharp"] for r in bandwidth[phase]), "preview changed rack position")
    print("OK · web25 candidate, nine bandwidth trials, same four sites on both maps")
    catalog = manifest("web26", "084d40ba2430d40b08a12b1d12fc1bed5d071056deec3ccc3c4db8919a9fb4c9")
    check(set(catalog) == set(navigation) | {"migrate_service_inventory.py", "records.sql"}
          and {k for k, v in navigation.items() if catalog[k] != v} == {
              "clusterpilot-web", "clusterpilot-cognition", "clusterpilot-services",
              "link_gateway.py", "current_receipts.py", "public/static/scene.js",
              "public/cognition.html", "public/static/cognition.css", "public/static/cognition.js"},
          "web26 unexpected package change")
    print("OK · web26 catalog migration, unchanged project, enrollment inputs and terrain")
    with (folder / "web21.tsv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.DictReader(stream, delimiter="\t"))
    sequence = [("seed", n) for n in "ABCD"] + [
        (phase, n) for phase in ("manual", "schedule") for n in "ABC"]
    check([(r["phase"], r["node"]) for r in rows] == sequence, "unexpected web21 sequence")
    check(len({r["request"] for r in rows}) == len(rows), "duplicate inventory receipt")
    expected = {"seed": [395, 90, 4, 15, 0], "manual": [400, 92, 4, 15, 3],
                "schedule": [394, 91, 4, 15, 10]}
    latest = {}
    for row in rows:
        phase, node = row["phase"], row["node"]
        count = int(row["current"])
        containers = sum(int(row[k]) for k in ("compose", "docker") if row[k] != "-")
        check(count == int(row["systemd"]) + containers and
              0 <= int(row["running_containers"]) <= min(containers, int(row["running"])) and
              0 <= int(row["failed"]) <= count - int(row["running"]), "invalid source totals")
        check((row["compose"] == "-") == (row["docker"] == "-") == (node == "A"),
              "wrong container scope")
        if phase == "seed":
            check(node not in latest and row["next"] == row["accepted"] == "-" and
                  row["request"] == row["anchor"], "unexpected seed")
        else:
            old = latest[node]
            check(old["observed"] < row["observed"] < row["next"]
                  and row["outcome"] in ("changed", "unchanged"), "unexpected inventory observation")
            anchor = row["request"] if row["outcome"] == "changed" else old["anchor"]
            check(row["anchor"] == anchor, "wrong inventory anchor")
            if phase == "schedule":
                due = datetime.fromisoformat(old["next"])
                elapsed = datetime.fromisoformat(row["observed"]) - due
                check(0 <= elapsed.total_seconds() < 60 and
                      (datetime.fromisoformat(row["next"]) - due).total_seconds() == 86400 and
                      int(row["accepted"]) == int(old["accepted"]) + 1 == 2,
                      "unexpected schedule, catch-up or extra read")
        latest[node] = row
        if node == ("D" if phase == "seed" else "C"):
            totals = [sum(int(r[key]) for r in latest.values())
                      for key in ("current", "running", "failed", "running_containers", "history")]
            check(totals == expected[phase], "unexpected inventory totals at " + phase)
            print(f"OK · web21 {phase}, current/running/failed/containers running/history {totals}")
    check(latest["D"]["phase"] == "seed", "D must retain the original dated observation")
    with (folder / "web22.tsv").open(encoding="utf-8", newline="") as stream:
        counts = list(csv.DictReader(stream, delimiter="\t"))
    check([r["device"] for r in counts] == list("ABCD"), "web22 device rows")
    for r in counts:
        old = latest[r["device"]]
        containers = sum(int(old[k]) for k in ("compose", "docker") if old[k] != "-")
        check(all(r[k] == old[k] for k in ("current", "history", "running", "failed"))
              and int(r["containers"]) == containers and int(r["unrecognized_running"]) == 0,
              "web22 compared a different inventory")
    check([sum(int(r[k]) for r in counts) for k in ("system", "deployments", "unrecognized", "linked")]
          == [329, 6, 1, 5], "web22 grouping counts")
    print("OK · web22 four original observations, six deployments, five previously linked records")
    with (folder / "web22-reports.tsv").open(encoding="utf-8", newline="") as stream:
        reports = list(csv.DictReader(stream, delimiter="\t"))
    check(len(reports) == 22, "web22 observation count")
    prior, observed = -1, {}
    for report in reports:
        at = int(report["check_s"])
        check(prior < at < 720 and report["delivery"] == "confirmed", "web22 report window")
        prior = at
        for node in ("A", "B", "C", "Mac"):
            if report[node] == "-":
                check(node not in observed, "lost an observed node")
                continue
            stamp = int(report[node])
            check(observed.get(node, 0) <= stamp <= at < stamp + 75, "unexpected report age or order")
            observed[node] = stamp
        check((len(observed) == 4) == (at == 249), "wrong first complete observation")
    check(prior == 249, "missing complete observation")
    print("OK · web22 four fresh reports and confirmed delivery at +249s")


def main():
    env = load("observations.json")
    hashes = env["frontend_sha256"]
    check(len(hashes["observed"]) == 4 and hashes["observed"] == hashes["eb1232f"], "old frontend")
    check(all(v != hashes["72411ad"][k] for k, v in hashes["observed"].items()), "candidate changed")
    check(env["remote_reads"][-1]["error"] == "unreachable", "remote result changed")
    failed = load("interrupted.json")
    check(failed["entry"]["state"] == "interrupted" and not failed["verified"]
          and not failed["log"]["operations"], "interrupted attempt changed")
    writer = load("organize-1797905570.json")
    reader = load("handoff-1797905570.json")
    check(writer["scope"] == "learn" and reader["scope"] == "recall+copy-101", "scope")
    change = writer["detail"]
    check(change["entry"]["state"] == "completed" and not change["verified"], "writer result")
    review = change["entry"]["review"]
    check(review["knowledge"]["paired"] and review["knowledge"]["current"] ==
          len(change["log"]["operations"]) == 23, "knowledge changes")
    count = collections.Counter(f["verdict"] for f in review["review"]["findings"])
    check(count == {"consistent": 3, "missing_evidence": 23}, "review evidence")
    check(reader["detail"]["entry"]["actor"] != change["entry"]["actor"], "identity reused")
    details = [x["reply"] for x in reader["trace"] if x["tool"] == "details"]
    check(any(x.get("note", {}).get("source") == "agent" for x in details if x.get("note")), "note")
    check(any(x["fields"].get("静态文件匹配的源码提交", {}).get("value", "").startswith("eb1232f")
              for x in details), "web facts not retrieved")
    observed = verify_read(reader["detail"], env["local_head"])
    check(reader["trace"][-1]["args"]["request"] == observed, "finish receipt")
    page = verify_read(load("page.json"), env["local_head"])
    check(len({observed, page, env["remote_reads"][-1]["request_id"]}) == 3, "request reuse")
    print("OK · frontend 4/4, remote unavailable, interrupted attempt, 23 edits, two independent local reads")


if __name__ == "__main__":
    main()
    old = verify_release("online", "6d9f14d4f66ab391ea9d63ab2c282dbd4827b12d03630bf0ca0374f018c4c16d",
                         (10, 12, 4, 5))
    new = verify_release("devices", "438318c7f6f27d027ccb7379a7927413e9e46b886aeb3afd67bd49e579bc857f",
                         (17, 24, 6, 9))
    for asset in ("index.html", "style.css", "static/app.js", "static/scene.js"):
        check(old["public/" + asset] == new["public/" + asset], "home preview changed")
    print("OK · web15 retained all four web13 home preview assets")
    manifest = (HERE.parent / "orbit" / "SHA256SUMS").read_bytes()
    check(hashlib.sha256(manifest).hexdigest() == "2a012ce0a043c9b47760c5007f77a049ed5ff5de21886ccd5cc2799a0a27c7c6",
          "web16 manifest changed")
    orbit = {name: digest for digest, name in (line.split("  ") for line in manifest.decode().splitlines())}
    check(orbit.keys() == new.keys() and {name for name in orbit if orbit[name] != new[name]} == {
        "link_gateway.py", "current_receipts.py", "public/static/cognition.js"
    }, "unexpected web16 changes")
    print("OK · web16 retained the web15 snapshot and all other web assets")
    spaces = verify_release("spaces", "69945f04a16669774cabea2c331e726873385a15716dd451ff4b0f1ba2efd71c",
                            (17, 24, 6, 9))
    check(spaces.keys() == orbit.keys() and {k for k in spaces if spaces[k] == orbit[k]} == {
        "exit-catalog.json", "public/index.html", "public/style.css"
    }, "unexpected web17 manifest difference")
    facts = load("../spaces/project.json")
    check([f for f in facts if f["type"] in {"object", "link", "level", "layer"}] ==
          [f for f in load("../devices/project.json") if f["type"] in {"object", "link", "level", "layer"}],
          "web17 graph structure changed")
    devices = {f["id"]: {} for f in facts if f["type"] == "object" and f["class"].get("entity") == "device"}
    for fact in facts:
        if fact["type"] == "attribute" and fact["object"] in devices:
            fields = devices[fact["object"]]
            check(fact["field"] not in fields, "ambiguous device attribute")
            fields[fact["field"]] = fact["value"]
    expected = {"A": ("北京", "城市"), "B": ("香港", "城市"), "C": ("东京", "城市"),
                "D": ("土耳其", "国家"), "Mac": (None, None)}
    indexed = {d["设备编号"]: d for d in devices.values()}
    check(len(indexed) == len(devices) and indexed.keys() == expected.keys(), "ambiguous device identity")
    for key, item in indexed.items():
        check((item.get("地区"), item.get("定位范围")) == expected[key], "unexpected device region")
        for field, limit in (("示意经度", 180), ("示意纬度", 90)):
            check(field not in item if key == "Mac" else abs(item[field]) <= limit, "unexpected map point")
    check(indexed["A"]["设备职责"] == "管理" and indexed["D"]["设备职责"] == "备用中继", "role changed")
    print("OK · web17 preserved deployment links, five device IDs, four indicative locations, Mac unlocated")
    final = verify_release("spaces", "b7986790c2e84c9142b03d6f66459b019ba694e4774d9417882b765fdc0ee82a",
                           (17, 24, 6, 9), "SHA256SUMS.web18")
    check(final.keys() == spaces.keys() and {k for k in final if final[k] != spaces[k]} == {
        "link_gateway.py", "current_receipts.py", "public/static/cognition.js"
    }, "unexpected web18 changes")
    print("OK · web18 changed only graph navigation and release tools, same snapshot and executables")
    retry = verify_release("spaces", "a8b2cd3262cee48ae89f5020bfff418f4eae8296f1ec9e6575c6e71c99801df1",
                           (17, 24, 6, 9), "SHA256SUMS.web19")
    check(retry.keys() == final.keys() and {k for k in retry if retry[k] != final[k]} == {
        "link_gateway.py", "current_receipts.py"
    }, "unexpected web19 changes")
    print("OK · web19 matches web18 except the two release tools")
    services = verify_release("spaces", "580dbc0981a1b8e0f28dd5b0022da8723b70173140e616ddc5f313d82a96529e",
                              (17, 24, 6, 9), "SHA256SUMS.web20")
    check(services.keys() == retry.keys() and {k for k in services if services[k] != retry[k]} == {
        "clusterpilot-cognition", "link_gateway.py", "current_receipts.py",
        "public/cognition.html", "public/static/cognition.css", "public/static/cognition.js"
    }, "unexpected web20 changes")
    print("OK · web20 retained gateway, device management, catalog and project snapshot")
    verify_inventory(services)
