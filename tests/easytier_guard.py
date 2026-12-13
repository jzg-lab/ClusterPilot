"""Stop a disposable credential publisher on expiry, change, or projection drift."""
from contextlib import ExitStack
import json
from pathlib import Path
import socket
import sys
import tempfile
import time

from easytier_lab import Lab, LOOP, ROOT, check, stop, wait_for
from easytier_membership import Publication
from easytier_shared import shared


def trial(lab):
    root = lab.directory
    contact = root / "E"
    run = root / "private"
    run.mkdir(mode=0o700)
    members = ("C", "Mac")
    pub = Publication(lab, members)
    stop(lab.procs["Watch"])
    lab.launch_apps()
    shared(lab)
    first, digest = pub.publish(1, members, ttl=26)
    pub.call("init", contact, lab.network, "E", pub.signer / "public.key", first)
    info = json.loads(first.read_bytes())["policy"]
    config = root / "local.json"
    config.write_text(json.dumps(dict(core=lab.core, verifier=str(pub.cli), network=lab.network,
                                      ip=lab.ip["E"], rpc=lab.rpc["E"], relay=LOOP,
                                      port=int(lab.url["D"].split(":")[-1]))))

    def start():
        lab.spawn("E", [sys.executable, "-B", ROOT / "deploy/peer/admission_guard.py", config, contact, run],
                  ET_NETWORK_SECRET=lab.secret, ET_LOCAL_PRIVATE_KEY=lab.keys["E"])
        wait_for("publisher online", lambda: lab.ask("E", "node"), 9)
        pub.observe("E")
        wait_for("publisher evidence", lambda: (run / "state.json").exists(), 5)

    def halted():
        lab.procs["E"].wait(timeout=6)
        check(not (run / "state.json").exists(), "live marker left on disk")
        with socket.socket() as sock:
            check(sock.connect_ex((LOOP, lab.rpc["E"])) != 0, "orphaned publisher")

    start()
    for name in members:
        lab.start(name, ["D"], credential=pub.credentials[name])
    wait_for("outbound connection to D", lambda: any(row["status"] == 0 for row in
             lab.ask("E", "connector", "list")), 8)
    print("E connected to D", [x["hostname"] for x in lab.ask("E", "peer")], flush=True)
    lab.verify("guarded cold start", "PublicServer_D", 16)
    check(lab.ask("D", "credential", "list")["credentials"] == [], "D holds credentials")
    # A new signed version only narrows the old grant. Cannot copy old
    # authority data, extend member life or reuse a stale expected digest.
    def snapshot(*names):
        return json.dumps(dict(observed_unix=int(time.time()), members=[pub.public[n] for n in names])).encode()

    over = json.loads(snapshot(*members))
    over["members"][0]["expiry_unix"] += 1
    pub.call("renew", pub.signer, digest, stdin=json.dumps(over).encode(), fail=True)
    evil = json.loads(snapshot(*members))
    evil["members"][0]["secret"] = "invalid"
    pub.call("renew", pub.signer, digest, stdin=json.dumps(evil).encode(), fail=True)
    decision = pub.call("renew", pub.signer, digest, stdin=snapshot("C"))
    check(decision["version"] == 2, "wrong generation")
    pub.call("renew", pub.signer, digest, stdin=snapshot(*members), fail=True)
    record = pub.signer / f"{2:020}.signed"
    pub.call("apply", contact, record)
    halted()
    pub.call("guard", contact, digest, fail=True)
    pub.call("apply", contact, first, fail=True)
    start()
    pub.call("guard", contact, decision["digest"])
    (contact / "members.json").write_text("{}")
    halted()
    print("changed or tampered projection stops existing publisher", flush=True)
    end, _ = pub.publish(3, ("C",), ttl=7)
    expiry = json.loads(end.read_text())["policy"]["expires_unix"]
    pub.call("apply", contact, end)
    start()
    time.sleep(max(0, expiry - time.time()))
    halted()
    check(time.time() < expiry + 3, "publisher outlived decision")
    pub.call("render", contact, fail=True)
    pub.call("check", contact, fail=True)
    print("expired publication stopped", expiry, "first issued", info["issued_unix"], flush=True)


if __name__ == "__main__":
    with ExitStack() as stack:
        trial(Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory()))))
