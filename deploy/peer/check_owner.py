"""Use the owner's existing loopback interface. Never print credentials, prompts, settings or hostnames."""
import json
from pathlib import Path
from urllib import request, error

url = "http://127.0.0.1:7412"
client = request.build_opener(request.ProxyHandler({}))


def api(path, payload=None, auth=True):
    headers = {"Origin": url, "Content-Type": "application/json"}
    if auth:
        headers["Authorization"] = "Bearer " + Path("/etc/clusterpilot/ui.token").read_text().strip()
    req = request.Request(url + "/api/" + path, headers=headers, data=json.dumps(payload or {}).encode())
    with client.open(req, timeout=16) as res:
        return json.load(res)


def check_history(inventory):
    history = inventory.get("peer_history")
    assert history and history["source"] == "B" and history["target"] == "C" and history["agent"] == "observer"
    rows = history["rows"]
    assert 0 < len(rows) <= 40 and len({r["request_id"] for r in rows}) == len(rows)
    assert all(set(row) == {"request_id","state","target_version","sampled_at","recorded_at","action"} for row in rows)
    print("peer receipts", len(rows), "matching", sum(r["state"] == "matching_sample" for r in rows))
def main():
    for path in ("/", "/static/app.js", "/static/scene.js", "/style.css"):
        with client.open(url+path, timeout=5) as res:
            data = res.read()
            assert len(data) > 1024 and res.headers["Cache-Control"] == "no-store"
            print(path, len(data))
    try:
        api("inventory", auth=False)
        raise RuntimeError("missing owner authentication")
    except error.HTTPError as exc:
        assert exc.code == 403
        exc.close()
    assert "turns" in api("chat")
    settings = api("status")
    assert "key" not in settings and "error" not in settings
    print("owner checks ok")
    ids = set(api("nodes")["resource_nodes"])
    assert ids == {"B", "C", "Mac"}
    samples = {}
    for name in sorted(ids):
        for action in ("hostname", "resources"):
            reply = api(action, {"node": name})
            assert reply.get("node") == name and reply.get(action) and reply.get("sampled_at")
            print(name, action, reply["request_id"], flush=True)
            if action == "resources":
                samples[name] = reply["request_id"]
    inventory = api("inventory")
    assert inventory["source"] == "A"
    if inventory.get("peer_history"):
        check_history(inventory)
    rows = {n["id"]: n for n in inventory["nodes"]}
    for name in sorted(ids):
        row = rows[name]
        assert row["capacity"]["request_id"] == samples[name]
        print(name, row["link"], row["kind"], row["capacity"]["resources"]["arch"])
    if rows["Mac"].get("projects"):
        wanted = dict(node="Mac", project="ClusterPilot")
        projects = api("projects")
        assert projects["source"] == "A" and projects["agent"] == "management"
        assert rows["Mac"]["projects"] == projects["projects"]
        assert any(wanted.items() <= p.items() for p in projects["projects"])
        revision = api("revision", wanted)
        assert wanted.items() <= revision.items() and revision["revision"]["commit"]
        print("Mac project", revision["request_id"], revision["sampled_at"])
    results = api("candidates", dict(disk_mib="4096"))
    for row in results["nodes"]:
        assert row["request_id"] == samples[row["node"]]
        assert row["reason"] == ("fits" if row["resources"]["disk_available_bytes"] >= 4096*1048576 else "disk")
        print("disk gate", row["node"], row["reason"])
    assert {r["node"] for r in results["nodes"]} == ids


if __name__ == "__main__":
    main()
