"""Disposable management identities and mutually authenticated loopback processes.

One directory and signing key per device. Deliberately never pass a management
secret to another participant, the application nodes or the EasyTier CLI.
"""
from contextlib import ExitStack
from copy import deepcopy
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time

from easytier_lab import Lab, ROOT, LOOP, check, stop, wait_for


class Management:
    def __init__(self, lab):
        self.lab = lab
        self.root = lab.directory / "network"
        self.root.mkdir(mode=0o700)
        self.tool = str(Path(os.environ.get("CP_NETWORK", ROOT / "node-rs/target/debug/clusterpilot-network")).resolve())
        self.owner = "owner"
        self.pin = self.call("owner", self.owner, lab.network)["root"]
        self.nodes = {}
        self.plan = None
        self.head = None

    def file(self, value):
        path = self.root / ("transfer-" + secrets.token_hex(5) + ".json")
        path.write_text(json.dumps(value))
        return path

    def prefix(self, name):
        return []

    def call(self, cmd, name, *args, fail=False):
        proc = subprocess.run([*self.prefix(name), self.tool, cmd, self.root / name, *args], capture_output=True,
                              cwd=self.root, timeout=30)
        check((proc.returncode != 0) == fail, cmd + " " + name + " " + proc.stderr.decode()[:180])
        if fail:
            check(not proc.stdout, "failed operation returned network state")
            return
        return json.loads(proc.stdout)

    def device(self, name, *, incarnation=1, credential=None, domain=None, sync=None):
        identity = self.call("enroll", name, self.lab.network, name, self.pin)
        spec = dict(incarnation=incarnation, domain=domain or "site-" + name, ipv4=self.lab.ip[name],
                    sync=sync or f"{LOOP}:{self.lab.port()}", credential=credential)
        row = self.call("request", name, self.file(spec))
        check(row["public"] == identity["public"] and row["id"] == name, "wrong enrollment proof")
        self.nodes[name] = row
        return row

    def start(self, name):
        proc = "network-" + name
        endpoint = self.nodes[name]["sync"]
        self.lab.spawn(proc, [self.tool, "serve", self.root / name, endpoint])

        def listening():
            check(self.lab.procs[proc].poll() is None, "peer endpoint exited")
            with socket.create_connection((LOOP, int(endpoint.split(":")[1])), timeout=1):
                return True

        wait_for("control listener", listening, 8)

    def stop(self, name):
        stop(self.lab.procs["network-" + name])

    def bootstrap(self, ids, managers, publishers=(), contacts=(), ttl=480):
        now = int(time.time())
        self.plan = dict(network=self.lab.network, version=1, previous="", issued_unix=now,
                         expires_unix=now + ttl, managers=list(managers), publishers=list(publishers),
                         contacts=list(contacts), devices=[self.nodes[n] for n in ids])
        file = self.file(self.plan)
        digest = self.call("review", self.owner, file)["digest"]
        self.head = self.call("bootstrap", self.owner, file, digest)["head"]
        check(self.head["version"] == 1 and digest == self.head["digest"], "genesis mismatch")
        initial = self.export(self.owner)
        for name in ids:
            self.install(name, initial)

    def export(self, name):
        data = self.call("export", name)
        check("secret" not in json.dumps(data) and "private" not in json.dumps(data), "private material exported")
        return self.file(data)

    def install(self, name, path):
        status = self.call("install", name, path, self.head["digest"])
        check(status["head"] == self.head, "incomplete handoff")

    def candidate(self):
        return dict(deepcopy(self.plan), version=self.head["version"] + 1,
                    previous=self.head["digest"], issued_unix=int(time.time()))

    def approve(self, name, plan, *, owner=False):
        path = self.file(plan)
        review = self.call("review", name, path)
        check(review["owner_required"] == owner, "wrong privilege boundary")
        digest = review["digest"]
        args = []
        if owner:
            self.install(self.owner, self.export(name))
            self.call("approve", name, path, digest, fail=True)
            designation = self.call("designate", self.owner, path, digest)
            args.append(self.file(designation))
        result = self.call("approve", name, path, digest, *args)
        check(result["head"]["digest"] == digest and result["outcome"] == "committed", "wrong decision")
        self.head, self.plan = result["head"], plan
        check(not result["runtime_verified"] and not result["revocation_proven"], "fabricated runtime proof")
        return result

    def caught_up(self, name):
        return self.call("status", name)["head"] == self.head

    def converged(self, managers, timeout=20):
        busy = 0

        def complete():
            nonlocal busy
            for manager in managers:
                try:
                    s = self.call("status", manager)
                except RuntimeError as error:
                    if "network operation failed (WouldBlock)" not in str(error):
                        raise
                    busy += 1
                    return False
                if s["head"] != self.head or s["pending"]:
                    return False
                check(len(s["saved"]) == len(self.plan["devices"]), "receipt count")
            return True
        try:
            wait_for("all signed receipts on each manager", complete, timeout)
            if busy:
                print("manager status lock contention retries", busy, flush=True)
        except TimeoutError as error:
            evidence = {}
            for manager in managers:
                try:
                    status = self.call("status", manager)
                    evidence[manager] = {
                        "head": status.get("head"),
                        "pending": status.get("pending"),
                        "saved_receipts": len(status.get("saved", [])),
                    }
                except (RuntimeError, KeyError, TypeError, ValueError) as detail:
                    evidence[manager] = {"unavailable": type(detail).__name__}
            raise TimeoutError(f"{error}; manager convergence snapshot={evidence}") from error


def trial(stack, root):
    ids = tuple("host" + secrets.token_hex(4) for _ in range(7))
    first, second, third, laptop, watcher, extra, late = ids
    lab = Lab(stack, root, nodes=sorted(ids), origin=first, dest=third)
    group = Management(lab)
    for name in ids:
        group.device(name)
    original = ids[:3]
    group.bootstrap(ids[:5], original)
    genesis = group.export(first)
    for name in ids[:5]:
        group.start(name)
    group.converged(original)
    initial = group.call("members", first)
    def changes(device, head):
        return group.call("members-since", device, str(head["version"]), head["digest"])
    check(changes(first, initial)["changes"] == [], "duplicate changed membership")
    for version, digest in [("0", initial["digest"]), ("2", initial["digest"]), ("1", "mismatch")]:
        group.call("members-since", first, version, digest, fail=True)
    status = group.call("status", first)
    check(status["required"] == 2 and status["survives_one_manager_domain_loss"], "failure domain")
    group.stop(first)
    group.stop(watcher)
    group.stop(third)
    change = group.call("draft", second, "add", group.file(group.nodes[extra]))
    wrong = deepcopy(group.nodes[extra])
    wrong["domain"] = "different-site"
    group.call("draft", second, "add", group.file(wrong), fail=True)
    path = group.file(change)
    digest = group.call("review", second, path)["digest"]
    group.call("approve", watcher, path, digest, fail=True)
    group.call("approve", second, path, digest, fail=True)
    group.stop(second)
    group.start(second)
    check(group.caught_up(second), "minority changed the head")
    group.start(third)
    report = group.approve(second, change)
    check(set(report["pending"]) == {first, watcher, extra}, "incorrect offline receipts")
    check(group.caught_up(laptop) and group.caught_up(third), "missing push")
    update = changes(third, initial)
    check(not update["missed"] and "snapshot" not in update and
          {"device": extra, "kind": "joined"} in update["changes"], "missing enrollment change")
    group.install(extra, group.export(second))
    group.start(extra)
    group.call("install", extra, genesis, group.head["digest"], fail=True)
    check(group.call("approve", second, path, digest)["outcome"] == "already_committed", "duplicate")
    print("minority blocked, two managers committed once, offline nodes pending", flush=True)

    change = group.call("draft", third, "managers", second, third, laptop)
    group.approve(third, change, owner=True)
    group.start(first)
    group.start(watcher)
    wait_for("catch up across two versions", lambda: group.caught_up(first) and group.caught_up(watcher), 20)
    group.converged(change["managers"])
    gap = changes(first, initial)
    check(gap["missed"] and gap["snapshot"] == group.call("members", first) and
          not gap["snapshot"]["members"][first]["manager"], "missed change not recovered")
    check(changes(first, gap)["changes"] == [], "same head must be idempotent")
    group.call("members-since", first, "2", gap["digest"], fail=True)
    print("original manager offline during replacement, missed versions recovered", flush=True)

    change = group.candidate()
    change["devices"].append(group.nodes[late])
    path = group.file(change)
    digest = group.call("review", laptop, path)["digest"]
    group.call("approve", first, path, digest, fail=True)
    group.call("approve", laptop, path, "wrong-reviewed-hash", fail=True)
    group.stop(second)
    group.approve(laptop, change)
    group.install(late, group.export(laptop))
    group.start(second)
    group.start(late)
    group.converged(change["managers"])
    print("new manager approved, former manager denied, all enrolled devices acknowledged",
          group.head["version"], group.head["digest"][:12], flush=True)

    before = group.call("draft", third, "retire", watcher)
    group.approve(third, before)
    check(not group.call("status", watcher)["enrolled"], "removed member still enrolled")
    group.call("sync", watcher, fail=True)
    bad = group.candidate()
    bad["devices"].append(group.nodes[watcher])
    group.call("review", laptop, group.file(bad), fail=True)
    bad["devices"][-1]["incarnation"] += 1
    group.call("review", laptop, group.file(bad), fail=True)

    # Corruption, omitted history, duplicated voter and wrong parent.
    data = group.call("export", third)
    repeated, parent, owner = (deepcopy(data) for _ in range(3))
    repeated[-1]["votes"] = [repeated[-1]["votes"][0]] * 3
    parent[-1]["approval"]["plan"]["previous"] = ""
    owner[2]["approval"]["owner"] = None
    for bad in (data[:1]+data[2:], repeated, parent, owner):
        group.call("install", second, group.file(bad), group.head["digest"], fail=True)
        check(group.caught_up(second), "invalid chain changed a device")
    print("revoked identity, stale keys and corrupt certificates rejected", flush=True)

    # Reinstallation on the same host name cannot bring back previous keys.
    # Test the old identity again while the new generation holds its address.
    group.stop(watcher)
    old_dir = group.root / "retired"
    (group.root / watcher).rename(old_dir)
    replacement = group.device(watcher, incarnation=2)
    change = group.call("draft", second, "add", group.file(replacement))
    group.approve(second, change)
    approved = group.export(second)
    group.install(watcher, approved)
    group.start(watcher)
    group.install("retired", approved)
    replacement_view = changes(second, initial)
    check({"device": watcher, "kind": "replaced"} in replacement_view["changes"] and
          replacement_view["snapshot"]["members"][watcher]["generation"] == 2,
          "reinstallation reused the old identity")
    group.call("members-since", watcher, "1", initial["digest"], fail=True)
    group.call("members-since", "retired", "1", initial["digest"], fail=True)
    check(not group.call("status", "retired")["enrolled"], "old keys inherited the new membership")
    group.call("sync", "retired", fail=True)
    group.converged(change["managers"])
    print("new generation installed, prior identity cannot rejoin", flush=True)

    # Two distinct operations reach different managers with the same parent.
    # Neither the losing operation nor a retried proposal may silently rebase.
    drafts, procs = {}, []
    for who, host, ip in ((third, extra, "10.245.77.213"), (laptop, late, "10.245.77.214")):
        candidate = group.call("draft", who, "move", host, ip, group.nodes[host]["sync"])
        path = group.file(candidate)
        digest = group.call("review", who, path)["digest"]
        drafts[digest] = (who, path)
    for digest, (who, path) in drafts.items():
        proc = subprocess.Popen([group.tool, "approve", group.root / who, path, digest],
                                cwd=group.root, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        stack.callback(stop, proc)
        procs.append(proc)
    responses = []
    for proc in procs:
        raw, err = proc.communicate(timeout=30)
        if proc.returncode == 0:
            responses.append(json.loads(raw)["decided"]["digest"])
        else:
            check(b"network operation rejected" in err, "approval process failed unexpectedly")
    if not responses:
        # A split prepare round can preempt both proposers. The retried
        # operation must first recover any previously accepted value.
        digest, (who, path) = next(iter(drafts.items()))
        responses.append(group.call("approve", who, path, digest)["decided"]["digest"])
    check(len(set(responses)) == 1 and responses[0] in drafts, "divergent decisions")
    group.head = dict(version=change["version"] + 1, digest=responses[0])
    group.plan = json.loads(drafts[responses[0]][1].read_text())
    group.converged(change["managers"])
    for digest, (who, path) in drafts.items():
        if digest != responses[0]:
            group.call("approve", who, path, digest, fail=True)
    print("concurrent approvals converged", group.head["version"], responses[0][:12], flush=True)


if __name__ == "__main__":
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="cp-network-management-") as folder, ExitStack() as stack:
        trial(stack, Path(folder))
