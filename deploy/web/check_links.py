"""Owner-only live network check from the enrolled Mac. Read-only by default.

--round-trip changes ONLY contact repair order D/B then B/D, and requires
every observer to be healthy on both contacts. No connectors are removed.
"""
import argparse
from contextlib import contextmanager
import http.client
from http.cookies import SimpleCookie
import json
import time

from check_owner import check, handoff, HOST


@contextmanager
def owner():
    c = http.client.HTTPSConnection(HOST, timeout=12)
    cookie = None

    def request(path, data, status=200):
        headers = {"Content-Type": "application/json", "Origin": "https://" + HOST}
        if cookie:
            headers["Cookie"] = cookie
        c.request("POST", path, json.dumps(data), headers)
        res = c.getresponse()
        raw = res.read(65537)
        if status == "preview" and res.status == 409:
            check("no-store" in res.getheader("Cache-Control", ""), "cacheable stale preview")
            return None
        check(res.status == (200 if status == "preview" else status) and len(raw) < 65537 and "no-store" in res.getheader("Cache-Control", ""),
              f"{path} returned {res.status}")
        if path == "/auth/connect":
            jar = SimpleCookie()
            jar.load(res.getheader("Set-Cookie", ""))
            item = jar["__Host-clusterpilot"]
            check(item["secure"] and item["httponly"] and not item["max-age"], "temporary owner access only")
            return item.OutputString(attrs=[])
        return json.loads(raw) if raw else None

    try:
        request("/api/network/status", {}, 401)
        cookie = request("/auth/connect", {"ticket": handoff(), "remember": False}, 204)
        yield request
    finally:
        try:
            if cookie:
                request("/logout", {}, 204)
        finally:
            c.close()


def check_state(request, timeout=0, expected=None):
    end = time.monotonic() + timeout
    while True:
        data = request("/api/network/status", {})
        p = data["policy"]
        check(data["directFirst"] and set(data["contacts"]) == {"B", "D"}, "contact registry")
        if expected:
            check(p == expected, "order changed concurrently")
        nodes = {n["node"]: n["state"] for n in data["nodes"]}
        ready = nodes == {k: "applied" for k in ("A", "B", "C", "Mac")}
        if ready or time.monotonic() >= end:
            print("revision", p["revision"], p["primary"], p["standby"], nodes, flush=True)
            print("same public origin", data.get("sharedEgress", []), "publisher",
                  data.get("standbyAdmission", {}).get("state", "unknown"), flush=True)
            print("observed", data["asOfMs"], [(v["from"], v["to"], v["via"]) for v in data["paths"]], flush=True)
            if timeout:
                check(ready, "awaiting applied observations")
            return p
        time.sleep(2)


def confirmed(data):
    d = data.get("readDelivery", {})
    now = data["asOfMs"]
    if d.get("state") != "confirmed":
        return False
    check(d["version"] >= 1 and d["routeListed"] and d["windowConfirmed"] and not d["withdraw"]
          and d["recipients"] == [dict(node=x, confirmed=True) for x in "BC"]
          and -1000 <= now - d["observedAtMs"] < 40000
          and now < d["validUntilMs"] == min(d["deviceUntilMs"], d["windowUntilMs"])
          and d["validUntilMs"] <= d["observedAtMs"] + 604800000, "invalid read evidence")
    return True


def publishers(state, request):
    roster = request("/api/network/publishers", {})
    check(roster["revision"] == state["publisherDevices"]["revision"], "publisher decision changed")
    approved = {item["id"] for item in roster["devices"] if item["mode"] == "enabled"}
    running = {item["id"] for item in roster["devices"] if item["state"] == "running"}
    check(running <= approved, "unapproved publisher")
    check(all(set(item) <= {"id", "name", "mode", "host", "state", "changedAtMs", "observedAtMs",
                           "generation", "expiresAtMs", "revision"} for item in roster["devices"]), "publisher fields")
    for item in roster["devices"]:
        if item["state"] == "running":
            check(item["generation"] == state["standbyAdmission"]["generation"]
                  and item["expiresAtMs"] == state["standbyAdmission"]["expiresAtMs"]
                  and item["expiresAtMs"] > state["asOfMs"]
                  and -10000 <= state["asOfMs"] - item["observedAtMs"] < 45000, "publisher proof")
    return bool(running) and running == set(state["admissionPublishers"]) - {"B", "A"} and any(
        item["id"] in running and item["host"] == "Mac" for item in roster["devices"])


def recheck(request, node, revision):
    # A new node observation can invalidate an otherwise healthy report.
    # Retry the read-only pair, never a change to the network.
    for _ in range(8):
        args = dict(node=node, revision=revision)
        initial = request("/api/network/removal-preview", args)
        check(len(initial["reviewId"]) == 24 and not initial["rechecked"], "review not issued")
        current = request("/api/network/removal-review", dict(args, reviewId=initial["reviewId"]), "preview")
        if current is None:
            continue
        check(current["rechecked"] and current["evidenceId"] == initial["evidenceId"] and
              current["validUntilMs"] == initial["validUntilMs"] and not current["canRemove"],
              "review extended or authorized an exit")
        if node == "Mac":
            check(current["nextAction"] == "verify_project_copy" and
                  any(i["id"] == "ClusterPilot" and i["reason"] == "project_copy_unverified"
                      for i in current["resources"]), "missing project dependency")
        print("rechecked", node, current["nextAction"], "evidence", current["evidenceId"][:12])
        return current
    raise RuntimeError("no stable pair of removal observations")


def trial(round_trip=False, wait=0, delivery=False, publisher=False, review=False):
    with owner() as request:
        p = check_state(request, wait or (50 if round_trip else 0))
        if publisher:
            end = time.monotonic() + wait
            while True:
                state = request("/api/network/status", {})
                if publishers(state, request):
                    print("independent publisher confirmed, registry", state["publisherDevices"]["revision"],
                          "publication", state["standbyAdmission"]["generation"])
                    break
                check(time.monotonic() < end, "publisher unavailable")
                time.sleep(2)
        if delivery:
            end = time.monotonic() + wait
            while True:
                state = request("/api/network/status", {})
                check(state["policy"] == p, "order changed")
                if confirmed(state):
                    print("read delivery", state["readDelivery"]["version"], "both recipients and C grant confirmed")
                    break
                check(time.monotonic() < end, "delivery pending or expired")
                time.sleep(2)
        for node in ("B", "C", "Mac", "D"):
            v = (recheck(request, node, p["revision"]) if review else
                 request("/api/network/removal-preview", {"node": node, "revision": p["revision"]}))
            check(v["node"] == node and v["canRemove"] is False and v["unknown"], "unverified exit")
            check(len(v["evidenceId"]) == 64 and 0 < v["validUntilMs"] - v["asOfMs"] <= 30000,
                  "invalid evidence lifetime")
            if node != "D":
                check(v["catalogGeneration"] >= 1 and
                      {node + "-hostname", node + "-resources"} <=
                      {item["id"] for item in v["resources"] if item["reason"] == "named_endpoint_lost"},
                      "named operation lost from the preview")
            blockers = [x["reason"] for x in v["blockers"]]
            if delivery and node in ("B", "C"):
                check(confirmed(v) and "active_peer_grant" in blockers
                      and v["validUntilMs"] <= v["readDelivery"]["validUntilMs"], "unreported B/C grant")
                if node == "B":
                    independent = bool(set(state["admissionPublishers"]) - {"A", "B"})
                    check(("no_independent_publisher" in blockers or "sole_admission_publisher" in blockers)
                          != independent, "publisher dependence not reported")
            elif delivery:
                check("readDelivery" not in v, "unrelated grant")
            if publisher and node == "Mac":
                check("publisher_on_member" in blockers, "missing Mac dependency")
            if publisher and node == "D":
                check(any(x["reason"] == "publisher_relay_dependency" for x in v["unknown"]), "missing relay")
            print("preview", node, blockers, "unconfirmed", len(v["unknown"]))
        if not round_trip:
            return
        check(p["primary"] == "B" and p["standby"] == "D", "not at baseline")

        def set_order(rev, primary, standby):
            req = dict(revision=rev, primary=primary, standby=standby)
            expected = dict(req, revision=rev + 1)
            for _ in range(2):
                order = request("/api/network/failover", req)
                check(order["policy"] == expected, "unexpected change")
            return expected

        temp = dict(revision=p["revision"] + 1, primary="D", standby="B")
        try:
            check_state(request, 75, set_order(p["revision"], "D", "B"))
        finally:
            current = request("/api/network/status", {})["policy"]
            if current == temp:
                check_state(request, 75, set_order(temp["revision"], "B", "D"))
            else:
                check(current == p, "another decision superseded this check, do not overwrite")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--round-trip", action="store_true")
    parser.add_argument("--delivery", action="store_true", help="check both B/C acknowledgements and exit blockers")
    parser.add_argument("--wait", type=int, choices=range(0, 91), default=0, metavar="SECONDS")
    parser.add_argument("--publisher", action="store_true", help="require a healthy independent Mac publisher")
    parser.add_argument("--review", action="store_true", help="recheck short-lived removal evidence")
    args = parser.parse_args()
    trial(args.round_trip, args.wait, args.delivery, args.publisher, args.review)
