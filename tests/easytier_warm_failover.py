"""P6/P7 and M2/M3 with an actual untrusted shared relay and an independent publisher.

No A service, online signer or management tunnel. Loopback-only disposable
credentials, no TUN. Budget 45 s to a *new* read after each lost contact.
A previously accepted task must finish on C within the original eight seconds.
"""

from contextlib import ExitStack
import json
from pathlib import Path
import subprocess
import tempfile
import time

from easytier_lab import Lab, LOOP, check, stop, wait_for
from easytier_membership import Publication
from easytier_removal import check_done, read_local, submit
from easytier_shared import shared

HOP = "PublicServer_D"
MEMBERS = ("Mac", "C")
BUDGET = 45


def trial(lab):
    d = lab.directory
    issue = Publication(lab, MEMBERS)
    stop(lab.procs["Watch"])
    order, _ = issue.publish(1, MEMBERS, ttl=480)
    for name in ("B", "E"):
        issue.call("init", d / name, lab.network, name, issue.signer / "public.key", order)
    # Make accidental use of an on-line signer impossible.
    (issue.signer / "signer.pk8").unlink()
    lab.launch_apps(task_mode=True)
    target = lab.procs["rust"]
    issuer = lab.procs["Watch"]

    def publisher(role):
        issue.call("check", d / role)
        lab.start(role, ["D"] if role == "E" else [], member_file=d / role / "members.json",
                  outbound_only=role == "E")
        issue.observe(role)

    def clients():
        for name in MEMBERS:
            lab.start(name, ["B", "D"], credential=issue.credentials[name])

    def link(name, peer):
        return any(row["url"]["url"] == lab.url[peer] and row["status"] == 0
                   for row in lab.ask(name, "connector", "list"))

    def converge(stage, via, start):
        reply = lab.verify(stage, via, BUDGET)
        duration = time.monotonic() - start
        check(duration <= BUDGET, "missed recovery budget")
        check(target.poll() is None and issuer.poll() is not None, "target restarted or issuer alive")
        print(stage, "elapsed_ms", round(duration * 1000), "sample", reply["sampled_at"], flush=True)
        return reply

    def check_independent():
        check(lab.procs["B"].poll() is not None and issuer.poll() is not None, "unexpected issuer")
        check(all(link(n, "D") and not link(n, "B") for n in MEMBERS), "unexpected connector")
        check(link("E", "D") and not lab.ask("D", "credential", "list")["credentials"],
              "forwarder holds admission or E missing")

    publisher("B")
    clients()
    lab.verify("B only", "B", 20)
    shared(lab)
    publisher("E")
    wait_for("warm standby at all members", lambda: all(link(n, "D") for n in (*MEMBERS, "E")), 35)
    lab.verify("before loss of B", "B", 20)
    job = submit(lab)
    wait_for("job active", lambda: read_local(lab, job)["state"] == "running", 3)
    lost = time.monotonic()
    lab.procs["B"].kill()
    lab.procs["B"].wait(timeout=3)
    print("lost B", int(time.time() * 1000), "accepted", job["accepted_unix_ms"], job["task_id"], flush=True)
    converge("D after abrupt B loss", HOP, lost)
    check_independent()
    wait_for("completed job", lambda: read_local(lab, job)["state"] == "done", 8)
    result = check_done(lab, job)
    # The submitter has no review rights. Keep independent authentication
    # even when the review runs from the same remaining machine.
    denial = lab.task(lab.forward, lab.mac_service, "GET", job["task_id"], 403)
    check(denial.get("error") == "forbidden", "new path widened permissions")
    remote = lab.task(lab.forward, lab.watch_service, "GET", job["task_id"], 200)
    check(remote == result, "different result through D")
    cold = time.monotonic()
    for n in MEMBERS:
        stop(lab.procs[n])
    clients()
    last = converge("cold members via D", HOP, cold)
    check_independent()
    check(lab.task(lab.forward, lab.watch_service, "GET", job["task_id"], 200) == result,
          "lost receipt after restart")
    check([p.stem for p in (d / "receipts").glob("*.json")] == [job["task_id"]], "unexpected receipts")
    check(result["finished_unix_ms"] > job["accepted_unix_ms"], "no completion")
    print("single receipt", job["task_id"], result["finished_unix_ms"], flush=True)
    stop(lab.procs["D"])
    wait_for("all paths lost", lambda: lab.paths() == (None, None), BUDGET)
    failed = lab.query()
    check(failed.get("error") == "unreachable" and failed.get("last_success_at") == last["sampled_at"]
          and "hostname" not in failed and not failed.get("sampled_at"), "cached result during disconnection")
    print("no route", failed["request_id"], "last", failed["last_success_at"], flush=True)
    before = time.monotonic()
    publisher("B")
    recovered = converge("B returns", "B", before)
    check(recovered["request_id"] != failed["request_id"], "failed request replayed")
    # Explicitly restore a direct route in the isolated topology and check both endpoints.
    before = time.monotonic()
    subprocess.run([lab.cli, "-p", f"{LOOP}:{lab.rpc['Mac']}", "connector", "add", lab.url["C"]],
                   capture_output=True, check=True, timeout=5)
    converge("direct restored", "DIRECT", before)
    stop(lab.procs["B"])
    stop(lab.procs["E"])
    lab.verify("direct, no contact", "DIRECT", 15)
    rows = list(map(json.loads, (d / "rust.jsonl").read_text().splitlines()))
    check(not any(row["request_id"] == failed["request_id"] for row in rows), "late attempt, check evidence")
    check(target.poll() is None and read_local(lab, job) == result, "target changed")


if __name__ == "__main__":
    with ExitStack() as stack:
        trial(Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory()))))
