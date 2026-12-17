"""Loopback API migration checks. No external enrollment, workspace or live tokens."""
from contextlib import ExitStack
from http.client import HTTPConnection
from pathlib import Path
import json
import secrets
import socket
import subprocess
import sys
import tempfile
import time

from easytier_lab import LOOP, check, stop, wait_for
from local_tls import make_identity


def run(root, stack, controller, node):
    cert, key, ca = make_identity(root, "trial.invalid")
    tokens = {}
    for name in ("builder", "other", "service", "secondary", "inventory"):
        tokens[name] = secrets.token_hex(32)
        (root/name).write_text(tokens[name])

    def spawn(program, role, **args):
        path = root/(role+".json")
        path.write_text(json.dumps(args))
        proc = subprocess.Popen([program, role, path], cwd=root, stdin=subprocess.DEVNULL,
                                stdout=subprocess.DEVNULL)
        stack.callback(stop, proc)

        def listening():
            check(proc.poll() is None, role+" exited")
            with socket.create_connection((LOOP, int(args["listen"].split(":")[-1])), timeout=1):
                return True
        wait_for(role, listening, 10)
        return proc

    with socket.socket() as first, socket.socket() as second:
        first.bind((LOOP, 0))
        second.bind((LOOP, 0))
        api = first.getsockname()[1]
        tls = second.getsockname()[1]

    def get(path, who="builder", expected=200):
        h = HTTPConnection(LOOP, api, timeout=12)
        try:
            h.request("GET", "/v1/"+path, headers={"Authorization": "Bearer "+tokens[who]})
            response = h.getresponse()
            body = json.loads(response.read())
            check(response.status == expected, f"{who} {path} unexpected {response.status}")
            return body
        finally:
            h.close()

    checkout = root/"sample"
    refs = checkout/".git/refs/heads"
    refs.mkdir(parents=True)
    (checkout/".git/HEAD").write_text("ref: refs/heads/main\n")
    (refs/"main").write_text("a"*40+"\n")
    target = dict(listen=f"{LOOP}:{tls}", audit_file="node.log", node="Studio",
                  cert_file=str(cert), key_file=str(key), version=1,
                  projects={"website": str(checkout)},
                  callers=[dict(source="Mac", agent="builder", token_file="service",
                                require_deadline=True, read_resources=True, read_projects=["website"]),
                           dict(source="Mac", agent="other", token_file="secondary",
                                require_deadline=True, read_hostname=True)])
    client = dict(listen=f"{LOOP}:{api}", audit_file="controller.log", source="Mac",
                  agents={"builder": dict(token_file="builder", resource_nodes=["Studio"],
                                          project_nodes={"website": ["Studio"]}),
                          "other": dict(token_file="other", nodes=["Studio"])},
                  nodes={"Studio": dict(endpoint=f"https://trial.invalid:{tls}", private_ip=LOOP, ca_file=str(ca),
                                        agent_token_files=dict(builder="service", other="secondary"))})
    server = spawn(node, "node", **target)
    origin = spawn(controller, "controller", **client)
    base = "nodes/Studio/"
    project = base+"projects/website/"
    check(get("projects", "other")["projects"] == [], "hidden project visible")
    for action in (project+"history", project+"revision", base+"resources"):
        denied = get(action, "other", 403)
        check("revision" not in denied and "resources" not in denied, "leaked data")
    get(base+"hostname", "other")
    capacity = get(base+"resources")
    revision = get(project+"revision")
    check(get(project+"history")["last_success"]["revision"] == revision["revision"], "history mismatch")
    check(revision["revision"] == {"branch":"main", "commit":"a"*40}, "incorrect project")
    source_rows = [json.loads(row) for row in (root/"controller.log").read_text().splitlines()]
    node_rows = [json.loads(row) for row in (root/"node.log").read_text().splitlines()]
    result = {}
    for name, response in [("resources", capacity), ("revision", revision)]:
        rid = response["request_id"]
        [request] = [row for row in source_rows if row["request_id"] == rid]
        [executed] = [row for row in node_rows if row["request_id"] == rid]
        check(request["result"] == executed["result"] == "ok" and request["agent"] == "builder"
              and executed["agent"] == "builder" and request["source"] == executed["source"] == "Mac"
              and request["sampled_at"] == executed["sampled_at"] == response["sampled_at"]
              and request["deadline_ms"] > 0 and request[name] == response[name],
              "identity, time, ID or contents differ")
        result[name] = dict(response, at=request["at"])
    # Restart reading the existing journal. A later policy denial must remove
    # the materialized project view even though audit history remains durable.
    stop(origin)
    origin = spawn(controller, "controller", **client)
    check(get(project+"history")["last_success"]["request_id"] == revision["request_id"], "lost history")
    stop(server)
    target["version"] += 1
    target["callers"][0]["read_projects"] = []
    spawn(node, "node", **target)
    get(project+"revision", expected=403)
    history = get(project+"history")
    check(history["rows"] == [] and "last_success" not in history, "old revision exposed after denial")
    get(base+"resources")
    stop(origin)

    def blocked(config):
        path = root/"rejected.json"
        path.write_text(json.dumps(config))
        denied = subprocess.run([controller, "controller", path], cwd=root, stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=5)
        check(denied.returncode != 0 and not denied.stdout, "source policy downgrade accepted")

    # Adopt a local version without granting any new target permission.
    guarded = dict(client, policy_version=1, inventory_token_file="inventory")
    origin = spawn(controller, "controller", **guarded)
    get(base+"resources")
    stop(origin)
    floor = root/"controller.log.source-policy"
    check(floor.stat().st_mode & 0o777 == 0o600 and
          not any(value in floor.read_text() for value in tokens.values()), "unsafe policy state")
    blocked(client)
    changed = json.loads(json.dumps(guarded))
    changed["agents"]["builder"]["project_nodes"] = {}
    blocked(changed)
    (root/"builder").write_text(secrets.token_hex(32))
    blocked(guarded)
    (root/"builder").write_text(tokens["builder"])
    changed["policy_version"] = 2
    changed["agents"]["builder"]["expires_unix"] = int(time.time()) + 604900
    blocked(changed)
    expires = int(time.time()) + 4
    changed["agents"]["builder"]["expires_unix"] = expires
    origin = spawn(controller, "controller", **changed)
    check(get("projects")["projects"] == [], "removed project still visible")
    get(project+"history", expected=403)
    get(base+"resources")
    row = json.loads((root/"controller.log").read_text().splitlines()[-1])
    check(row["source_policy_version"] == 2 and row["deadline_ms"] <= expires*1000,
          "outgoing deadline exceeded the local grant")
    time.sleep(max(0, expires + .05 - time.time()))
    before = (root/"node.log").read_bytes()
    get(base+"resources", expected=403)
    check(get("nodes").get("resource_nodes", []) == [] and (root/"node.log").read_bytes() == before,
          "expired permission reached target or leaked through discovery")
    stop(origin)
    blocked(guarded)
    origin = spawn(controller, "controller", **changed)
    get(base+"resources", expected=403)
    get(base+"hostname", "other")
    stop(origin)

    # Inventory is a separate, authenticated view. Never resurrect a previous
    # subject's hostname, timestamp or last result when its grant expires.
    changed["policy_version"] = 3
    expires = int(time.time()) + 4
    changed["agents"]["other"]["expires_unix"] = expires
    origin = spawn(controller, "controller", **changed)
    get("inventory", "other", 401)
    [item] = get("inventory", "inventory")
    check("latest" not in item and "last_success" not in item, "old hostname visible after rotation")
    read = get(base+"hostname", "other")
    [item] = get("inventory", "inventory")
    check(item["latest"]["request_id"] == read["request_id"] and
          item["last_success"] == read["sampled_at"], "authorized hostname missing")
    time.sleep(max(0, expires + .05 - time.time()))
    for restart in (False, True):
        if restart:
            stop(origin)
            origin = spawn(controller, "controller", **changed)
        [item] = get("inventory", "inventory")
        check(item["agents"] == [] and "latest" not in item and "last_success" not in item,
              "expired hostname visible in inventory")
        get(base+"hostname", "other", 403)
    stop(origin)
    floor.unlink()
    blocked(client)
    print("Source policy rotation, expiry, regression and missing state checks passed", file=sys.stderr)
    return result


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work, ExitStack() as stack:
        print(json.dumps(run(Path(work).resolve(), stack, *[Path(x).resolve(strict=True) for x in sys.argv[1:]])))
