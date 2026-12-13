"""Exercise two separately restarted contacts. All identities and directories are disposable."""

import json
import os
import subprocess
import tempfile
import time
from contextlib import ExitStack
from pathlib import Path

from easytier_lab import Lab, ROOT, check, stop, wait_for


class Publication:
    """Test-only issuer. Consumers get the signed public projection, never the issuer's database."""

    def __init__(self, lab, members, *, issuer="Watch"):
        self.lab = lab
        self.d = lab.directory
        self.signer = self.d / "signer"
        self.cli = Path(
            os.environ.get("CP_MEMBERSHIP", ROOT / "node-rs/target/debug/clusterpilot-membership")
        ).resolve()
        self.issuer = issuer
        lab.start(issuer)
        self.credentials, self.public = {}, {}
        self.enroll(members)
        self.call("keygen", self.signer, lab.network)

    def enroll(self, members):
        for n in members:
            if n not in self.credentials:
                self.credentials[n] = self.lab.credential(n, self.issuer)
        store = json.loads((self.d / (self.issuer + "-lab-credentials.json")).read_text())
        fields = ("pubkey", "created_at_unix", "expiry_unix")
        for n in members:
            entry = dict(id="lab-" + n, **{k: store["lab-" + n][k] for k in fields})
            check(self.public.setdefault(n, entry) == entry, "member changed during a repeat enrollment")

    def call(self, *args, fail=False, stdin=None, status=0):
        # The running guard takes the same short, exclusive lock as apply.
        # A contended lock precedes any mutation and cannot prove a denial.
        deadline = time.monotonic() + 1
        while True:
            result = subprocess.run([self.cli, *args], input=stdin, capture_output=True, timeout=5, cwd=self.d)
            if result.returncode == 0 or result.stderr.strip() != b"Error: Kind(WouldBlock)":
                break
            check(time.monotonic() < deadline, "membership store remained locked during " + args[0])
            time.sleep(0.025)
        if fail:
            check(result.returncode != 0, "expected rejection: " + args[0])
            return
        check(result.returncode == status, "failed " + args[0] + ": " + result.stderr.decode()[:160])
        return json.loads(result.stdout)

    def publish(self, version, grants, ttl=300):
        now = int(time.time())
        path = self.d / "policy.json"
        data = dict(
            network=self.lab.network,
            version=version,
            issued_unix=now,
            expires_unix=now + ttl,
            members=[self.public[n] for n in grants],
        )
        path.write_text(json.dumps(data))
        report = self.call("sign", self.signer, path)
        signed = self.signer / f"{version:020}.signed"
        check(report["version"] == version and "secret" not in signed.read_text(), "unexpected publication")
        return signed, report["digest"]

    def review(self, expected, observations, *, max_age=60):
        inventory = self.d / "contacts.json"
        inventory.write_text(
            json.dumps(dict(network=self.lab.network, contacts=list(expected), max_age_seconds=max_age))
        )
        complete = all(value == "match" for value in expected.values())
        bundle = [{"from": name, "observation": data} for name, data in observations.items()]
        result = self.call(
            "review", self.signer, inventory, stdin=json.dumps(bundle).encode(), status=0 if complete else 3
        )
        states = {k: v["status"] for k, v in result["contacts"].items()}
        check(
            states == expected
            and result["all_metadata_match"] == complete
            and result["revocation_proven"] is False,
            "bad contact review",
        )
        print("review v" + str(result["version"]), states, flush=True)

    def observe(self, name, *, fail=False):
        raw = self.lab.ask(name, "credential", "list")
        report = self.call("observe", self.d / name, stdin=json.dumps(raw).encode(), fail=fail)
        if not fail:
            check(
                report["stage"] == "runtime_metadata_match" and not report["public_keys_verified_by_rpc"],
                "unexpected runtime observation",
            )
            print("local metadata", name, report["version"], report["active_members"], flush=True)
        return report


def run(lab):
    d = lab.directory
    members = ("Mac", "C")
    contacts = ("B", "D")
    publisher = Publication(lab, members)
    membership = publisher.call
    publish = publisher.publish
    credentials = publisher.credentials
    stop(lab.procs["Watch"])

    def cold_start(name):
        path = d / name
        membership("render", path)
        membership("check", path)
        projected = path / "members.json"
        check("secret" not in projected.read_text(), "unexpected private data")
        lab.start(name, member_file=projected)
        publisher.observe(name)
        for n in members:
            lab.start(n, [name], credential=credentials[n])

    def down(name):
        for n in members + (name,):
            stop(lab.procs[n])

    def arrived(name, n):
        return any(row["ipv4"] == lab.ip[n] and row["cost"] == "p2p" for row in lab.ask(name, "peer"))

    def shared(changed):
        # Both signed snapshots are intact. An old contact may advertise its
        # still-valid set to a newer contact, independently of on-disk checks.
        observations = {}
        for name in contacts:
            membership("render", d / name)
            lab.start(name, ["B"] if name == "D" else [], member_file=d / name / "members.json")
            observations[name] = publisher.observe(name)
        publisher.review({"B": "match", "D": "missing"}, {"B": observations["B"]})
        publisher.review({"B": "match", "D": "behind" if changed == "mixed" else "match"}, observations)
        wait_for("the two contacts have met", lambda: arrived("B", "D"), 10)
        time.sleep(2)
        publisher.review({"B": "stale", "D": "stale"}, observations, max_age=1)
        for n in members:
            lab.start(n, ["B"], credential=credentials[n])
        wait_for("retained member", lambda: arrived("B", "Mac"), 20)
        try:
            wait_for("C seen directly at updated B", lambda: arrived("B", "C"), 10)
        except TimeoutError:
            print("shared", changed, "C absent from B for 10 seconds", flush=True)
        else:
            check(changed == "mixed", "revoked C admitted after convergence")
            lab.verify("mixed contacts, D still authorizes C, both members only connect to B", "B")
            # C is currently the target. Revoke the *caller's* application
            # access on C while the same routes remain established.
            config = Path(lab.node_config)
            node = json.loads(config.read_text())
            node["callers"][0]["read_hostname"] = False
            node["version"] += 1
            config.write_text(json.dumps(node))
            lab.spawn("rust", [lab.rust_bin, lab.node_config])

            def denied():
                reply = lab.query()
                if reply.get("error") == "unreachable":
                    return None
                check(
                    reply.get("error") == "forbidden" and "hostname" not in reply,
                    "target policy rejected neither the caller nor the action",
                )
                return reply

            reply = wait_for("target-side denial", denied, 10)
            check(lab.path_ready("B"), "missing route during independent target denial")
            remote = json.loads((d / "rust.jsonl").read_text().splitlines()[-1])
            check(
                remote["request_id"] == reply["request_id"]
                and remote["version"] == node["version"]
                and remote["result"] == "forbidden"
                and "hostname" not in remote,
                "target audit mismatch",
            )
            print("service grant removed with network route intact", reply["request_id"], flush=True)
            node["callers"][0]["read_hostname"] = True
            node["version"] += 1
            config.write_text(json.dumps(node))
            lab.spawn("rust", [lab.rust_bin, lab.node_config])
        down("B")
        stop(lab.procs["D"])

    def after_revoke(name, last):
        cold_start(name)

        wait_for("retained member", lambda: arrived(name, "Mac"), 20)
        end = time.monotonic() + 10
        while time.monotonic() < end:
            check(not arrived(name, "C"), "revoked member was admitted")
            time.sleep(0.25)
        reply = lab.query()
        check(
            reply.get("error") == "unreachable"
            and reply.get("last_success_at") == last["sampled_at"]
            and not reply.get("hostname"),
            "bad service failure",
        )
        print(
            name,
            "v2 retained Mac and refused C after restart and stale file replacement",
            reply["request_id"],
            flush=True,
        )
        down(name)

    v1, first = publish(1, members)
    for name in contacts:
        report = membership("init", d / name, lab.network, name, publisher.signer / "public.key", v1)
        check(report["digest"] == first and report["active_members"] == 2, "wrong signed set")
        cold_start(name)
        lab.verify("signed v1 with issuer offline", name)
        down(name)

    v2, current = publish(2, ["Mac"])
    # D has never received the withdrawal. Explicitly demonstrate the offline window.
    for name in contacts:
        path = d / name
        if name == "D":
            cold_start(name)
            last = lab.verify("D still pending v2 (v1 not expired)", name)
            down(name)
        else:
            last = json.loads((d / "go.jsonl").read_text().splitlines()[-1])
        stale = (path / "members.json").read_bytes()
        running_v1 = None
        if name == "B":
            # Verify a pre-update observation cannot confirm a newly rendered set.
            lab.start(name, member_file=path / "members.json")
            running_v1 = json.dumps(lab.ask(name, "credential", "list")).encode()
            membership("observe", path, stdin=running_v1)
            stop(lab.procs[name])
        report = membership("apply", path, v2)
        check(report["digest"] == current and report["active_members"] == 1, "withdrawal failed")
        if running_v1:
            membership("observe", path, stdin=running_v1, fail=True)
        membership("apply", path, v1, fail=True)
        (path / "members.json").write_bytes(stale)
        membership("check", path, fail=True)
        after_revoke(name, last)
        if name == "B":
            shared("mixed")
    shared("converged")

    # A short publication clamps a longer-lived member. Never restart the
    # official process using just the projected file after the TTL.
    v3, _ = publish(3, members, ttl=12)
    membership("apply", d / "D", v3)
    cold_start("D")
    lab.verify("fresh short publication", "D", 8)
    expires = json.loads(v3.read_text())["policy"]["expires_unix"]
    time.sleep(max(0, expires + 1 - time.time()))
    membership("render", d / "D", fail=True)
    membership("check", d / "D", fail=True)
    print("expired publication, existing peer visible", arrived("D", "C"), flush=True)
    for n in members:
        stop(lab.procs[n])
    wait_for("old sessions have closed", lambda: all(not arrived("D", n) for n in members), 12)
    lab.start("C", ["D"], credential=credentials["C"])
    end = time.monotonic() + 10
    while time.monotonic() < end:
        check(not arrived("D", "C"), "expired membership permitted reentry")
        time.sleep(0.25)
    print("after expiry: render and check rejected, C absent for 10 seconds after fresh join", flush=True)


if __name__ == "__main__":
    with ExitStack() as stack:
        lab = Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory())))
        lab.launch_apps()
        run(lab)
