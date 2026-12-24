"""Opt-in live check from a configured owner Mac. Never log codes, cookies or device details."""

from pathlib import Path
import argparse
import http.client
import json
import re
import ssl
import subprocess
from http.cookies import SimpleCookie

HOST = "cluster.aglearn.ai"
ROOT = Path(__file__).resolve().parents[2]


def check(value, error):
    if not value:
        raise RuntimeError(error)


def handoff():
    """Use the Mac launcher's SSH policy without opening the owner's browser."""
    state = Path.home() / ".clusterpilot-ui"
    cmd = [
        "ssh",
        "-T",
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=12",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "ForwardAgent=no",
    ]
    if (state / "identity").is_file():
        cmd += [
            "-o",
            "IdentitiesOnly=yes",
            "-i",
            (state / "identity").read_text().strip(),
        ]
    cmd += [
        (state / "target").read_text().strip(),
        "/opt/clusterpilot-web/clusterpilot-web handoff",
    ]
    result = subprocess.run(
        cmd, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=30
    )
    ticket = result.stdout.strip()
    check(
        result.returncode == 0 and re.fullmatch(r"[A-Za-z0-9_-]{43}", ticket),
        "Mac handoff unavailable",
    )
    return ticket


def check_cognition(request):
    assets = ROOT / "ui/web-dist"
    files = [("/?view=cognition", "cognition.html"), ("/static/cognition.js", "static/cognition.js"),
             ("/static/cognition.css", "static/cognition.css")]
    if (assets / "static/terrain.bin").is_file():
        files.append(("/static/terrain.bin", "static/terrain.bin"))
    for path, name in files:
        check(request(path, 200) == (assets / name).read_bytes(), "protected asset mismatch " + name)

    def rpc(body):
        return json.loads(request("/api/cognition", 200, body))

    sample = rpc("workspace")
    check(sample.get("published") and sample["focus"] == 1 and not sample["demo"], "wrong workspace")
    at = sample["at"]
    fleet = sample.get("inventories")
    if fleet is not None:
        check({(s["node"], s["device"]) for s in fleet} ==
              {("A", 4294967295), ("B", 31), ("C", 32), ("D", 33)} and len(fleet) == 4, "wrong inventory")
        check(all(s["live"] and s["request"] and s["observed"] and s["coverage"] for s in fleet),
              "missing inventory")
        check(all(not s.get("schedule") for s in fleet if s["node"]=="D"), "unexpected relay grant")
    counts = []
    for depth in (1, 4):
        scene = rpc({"project": {"focus": {"at": at, "id": 1}, "depth": depth, "folded": [],
                                  "budget": {"scans": 4096, "output": 512}}})["scene"]
        nodes = {n["name"] for n in scene["view"]["nodes"]}
        check(not scene["view"]["truncated"] and "认知引擎" in nodes, "partial project")
        check(("SQLite" in nodes) == (depth == 4), "expected an indirect dependency")
        counts.append(len(scene["view"]["nodes"]))
    if fleet is None:
        check(counts == [9, 17] and len(scene["levels"]) == 6, "unexpected project projection")
    else:
        check(counts[0] >= 9 and counts[1] >= 17 and len(scene["levels"]) >= 6, "missing original facts")
        for scan in fleet:
            if "items" in scan:
                continue  # A rollback to the earlier reader still serves the complete workspace.
            detail = rpc({"inventory": {"id": scan["device"], "at": at}})
            check(detail["device"] == scan["device"] and detail["at"] == at
                  and detail["request"] == scan["request"], "wrong service detail")
            scan["items"] = detail["items"]
            check(sum(r["current"] for r in scan["items"]) == scan["current"]
                  and len(scan["items"]) == scan["current"]+scan["history"], "wrong service counts")
            check(all(r["object"] is not None or not r["projects"] for r in scan["items"]), "missing project")
        services = [(r["id"],s["device"]) for s in fleet for r in s["items"]]
        check(len({ref for ref,_ in services})==len(services), "duplicate service identities")
        deployed = {(f["source"],f["target"]) for item in scene["view"]["facts"]
                    if (f:=item["fact"]).get("kind")=="hosted_on"}
        linked = {(r.get("object", r["id"]), s["device"]) for s in fleet for r in s["items"]
                  if r.get("object", r["id"]) is not None}
        check(linked <= deployed, "missing registered device-to-service facts")
        check(not (set(services) - linked) & deployed, "unregistered service in graph")
        check(all(pair in services for pair in deployed if 10000<=pair[0]<500000), "unverified service")
        print("verified owner service lists", {s["node"]:sum(r["current"] for r in s["items"]) for s in fleet})
    names = {node["id"]: node["name"] for node in scene["view"]["nodes"]}
    placements = {(names[f["source"]], names[f["target"]]) for item in scene["view"]["facts"]
                  if (f := item["fact"]).get("kind") == "hosted_on" and (not fleet or not 10000 <= f["source"] < 500000)}
    check(placements == {
        ("认知引擎", "管理机 A"), ("管理网页", "管理机 A"),
        ("香港节点服务", "香港 B"), ("观察端", "香港 B"),
        ("东京节点服务", "东京 C"), ("备用中继", "土耳其 D"),
        ("本机资源中枢", "本机 Mac"), ("本机开发版", "本机 Mac"),
        ("本机工作树", "本机 Mac"), ("测试实验室", "本机 Mac"),
    }, "unexpected project placement")
    check(rpc({"read": {"op": "search", "term": "Rust 认知内核", "limit": 5}})["answer"]["nodes"][0]["name"]
          == "认知引擎", "alias search failed")
    sites = {}
    for node in scene["view"]["nodes"]:
        if node["class"] != {"entity": "device"}:
            continue
        answer = rpc({"read": {"op": "details", "object": {"id": node["id"], "at": at}, "wiki": False}})["answer"]
        check(answer["at"] == at, "stale device registration")
        fields = {name: entry["value"]["fact"]["value"] for name, entry in answer["fields"].items()
                  if entry.get("value") and not entry.get("conflict")}
        sites[node["id"]] = tuple(fields.get(k) for k in ("设备编号", "地区", "定位范围", "示意经度", "示意纬度"))
    check(sites == {
        4294967295: ("A", "北京", "城市", 116.4074, 39.9042), 31: ("B", "香港", "城市", 114.17, 22.32),
        32: ("C", "东京", "城市", 139.69, 35.68), 33: ("D", "土耳其", "国家", 35, 39),
        21: ("Mac", None, None, None, None)
    }, "unexpected device-to-project bindings")
    check(rpc("workspace")["at"] == at, "unstable workspace")
    print("verified four mapped sites, five bindings, graph assets, aliases and views", counts, "layers", len(scene["levels"]))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--handoff",
        action="store_true",
        help="verify the one-use Mac handoff and sign out",
    )
    parser.add_argument("--cognition", action="store_true", help="also verify the protected read-only project graph")
    parser.add_argument("--project", action="store_true", help="compare the Mac project with local Git HEAD")
    parser.add_argument("--frontend", action="store_true", help="verify authenticated pages and assets without querying managed nodes")
    parser.add_argument("--continuity", action="store_true", help="check read windows and project history")
    parser.add_argument("--window-version", type=int, default=3, choices=(2, 3),
                        help="expected policy version on C (use 2 for the archived r4 deployment)")
    args = parser.parse_args()
    if args.cognition and not args.frontend:
        parser.error("--cognition requires --frontend")
    if args.frontend and (args.project or args.continuity):
        parser.error("--frontend cannot be combined with node checks")
    if args.continuity:
        args.project = True
    context = ssl.create_default_context()
    conn = http.client.HTTPSConnection(HOST, context=context, timeout=30)
    session = {}

    def request(path, status, data=None):
        headers = {}
        if session:
            headers["Cookie"] = session["value"]
        if data is not None:
            headers.update(
                {"Origin": "https://" + HOST, "Content-Type": "application/json"}
            )
        conn.request(
            "GET" if data is None else "POST",
            path,
            None if data is None else json.dumps(data),
            headers,
        )
        res = conn.getresponse()
        body = res.read()
        check(
            res.status == status and "no-store" in res.getheader("Cache-Control", ""),
            f"{path} returned {res.status}, expected {status} with cache disabled",
        )
        if path in ("/login", "/auth/connect"):
            cookies = SimpleCookie()
            cookies.load(res.getheader("Set-Cookie", ""))
            c = cookies["__Host-clusterpilot"]
            session["value"] = c.OutputString(attrs=[])
            check(
                c["httponly"]
                and c["secure"]
                and c["samesite"] == "Strict"
                and c["path"] == "/"
                and not c["domain"]
                and c["max-age"] == ("2592000" if args.handoff else ""),
                "cookie attributes",
            )
        return body

    try:
        login = request("/", 200)
        check(
            login == (ROOT / "deploy/web/login/index.html").read_bytes(),
            "login page mismatch",
        )
        check(request("/access", 200) == login, "access shell mismatch")
        assertion = json.loads(request("/auth/login/start", 200, {}))["publicKey"]
        check(
            assertion["rpId"] == HOST
            and assertion["userVerification"] == "required"
            and not assertion.get("allowCredentials"),
            "passkey login settings",
        )
        request("/auth/access", 401, {})
        for path in ("/login.js", "/login.css"):
            check(
                request(path, 200)
                == (ROOT / "deploy/web/login" / path[1:]).read_bytes(),
                f"{path} differs from local build",
            )
        request("/api/inventory", 401, {})
        if args.cognition:
            check(request("/?view=cognition", 200) == login, "expected login before project access")
            request("/static/cognition.js", 404)
            request("/static/terrain.bin", 404)
            request("/api/cognition", 401, "workspace")
        if args.project:
            request("/api/projects", 401, {})
            request("/api/revision", 401, {})
        if args.handoff:
            request("/auth/connect", 204, {"ticket": handoff(), "remember": True})
        else:
            issued = subprocess.run(
                [str(ROOT / "ui/网页登录码.command")],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                timeout=40,
                check=True,
                text=True,
            )
            code = re.search(r"\b[A-Z2-7]{4}-[A-Z2-7]{4}-[A-Z2-7]{4}\b", issued.stdout)
            check(code is not None, "one-time login unavailable")
            request("/login", 204, {"code": code[0]})
        access = json.loads(request("/auth/access", 200, {}))
        check(
            access["fresh"]
            and [b["remember"] for b in access["browsers"] if b["current"]]
            == [args.handoff],
            "unexpected browser trust state",
        )
        print(
            "verified Mac handoff" if args.handoff else "verified one-time recovery",
            "and passkey settings",
        )
        for path in ("/", "/style.css", "/static/app.js", "/static/scene.js"):
            assets = ROOT / "ui/web-dist"
            home = "cognition.html" if (assets / "cognition.html").is_file() else "index.html"
            local = assets / (path[1:] or home)
            check(
                request(path, 200) == local.read_bytes(),
                "protected asset mismatch " + path,
            )
        if args.frontend:
            check(request("/?view=devices", 200) == (ROOT / "ui/web-dist/index.html").read_bytes(),
                  "device management entry mismatch")
            print("verified globe and device entry, four protected assets match")
            if args.cognition:
                check_cognition(request)
            return
        inventory = json.loads(request("/api/inventory", 200, {}))
        check(
            inventory["source"] == "A"
            and any(n["id"] == "C" for n in inventory["nodes"]),
            "expected owner inventory",
        )
        print(
            "verified domain login and assets, inventory size", len(inventory["nodes"])
        )
        if args.project:
            wanted = dict(project="ClusterPilot", node="Mac")
            directory = json.loads(request("/api/projects", 200, {}))
            check(directory["agent"] == "management" and directory["source"] == "A", "wrong project source")
            locations = directory["projects"]
            check(any(wanted.items() <= p.items() for p in locations), "project missing")
            reply = json.loads(request("/api/revision", 200, wanted))
            check(wanted.items() <= reply.items() and re.fullmatch("[a-f0-9]{32}", reply["request_id"]),
                  "unexpected checkout")
            def git(*args):
                return subprocess.check_output(["git", "-C", str(ROOT), *args], text=True, timeout=10).strip()
            check(reply["revision"] == dict(branch=git("branch", "--show-current") or None,
                                            commit=git("rev-parse", "HEAD")), "Git HEAD mismatch")
            updated = json.loads(request("/api/projects", 200, {}))
            check(any(wanted.items() <= p.items() and p.get("last_success_at") == reply["sampled_at"]
                      for p in updated["projects"]), "project history missing")
            print("verified Mac Git HEAD", reply["request_id"], reply["sampled_at"])
            if args.continuity:
                windows = next(n["read_windows"] for n in inventory["nodes"] if n["id"] == "C")
                current = windows[0]
                check(len(windows) == 1 and current["scope"] == dict(source="B", agent="observer", node="C",
                                              version=args.window_version,
                                              read_hostname=True, read_resources=True)
                      and current["result"] == "ok"
                      and current["read_until_unix"] - current["confirmed_unix"] == 604800,
                      "missing confirmation for B")
                history = json.loads(request("/api/projects", 200, wanted))
                check(wanted.items() <= history.items() and history["source"] == "A"
                      and history["agent"] == "management" and 0 < len(history["rows"]) <= 12
                      and any(row.get("revision") == reply["revision"]
                              and row["request_id"] == reply["request_id"] for row in history["rows"]),
                      "missing history entry")
                print("verified read window", current["confirmed_id"], "project history", len(history["rows"]))
        sample = json.loads(request("/api/resources", 200, {"node": "C"}))
        check(
            sample.get("resources")
            and sample.get("node") == "C"
            and re.fullmatch("[a-f0-9]{32}", sample["request_id"]),
            "target sample missing",
        )
        print("C resource request", sample["request_id"], sample["sampled_at"])
    finally:
        try:
            if session:
                request("/logout", 204, {})
                if args.cognition:
                    request("/api/cognition", 401, "workspace")
                session.clear()
                request("/auth/access", 401, {})
                request("/api/inventory", 401, {})
                print("signed out, unauthenticated inventory rejected")
        finally:
            conn.close()


if __name__ == "__main__":
    main()
