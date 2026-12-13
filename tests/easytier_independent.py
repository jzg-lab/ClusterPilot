"""Guarded admission on a separate role F. Disposable network and keys only.

E and F are separate processes on one test machine. F never holds the signing
key or original issuer database. Its lab network administrator role is explicit.
"""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from easytier_lab import Lab, LOOP, ROOT, check, stop, wait_for
from easytier_membership import Publication
from easytier_shared import shared

sys.path.insert(0, str(ROOT / "deploy/peer"))
from admission_guard import install_public
sys.path.pop(0)


def trial(lab):
    root, members = lab.directory, ("Mac", "C")
    pub = Publication(lab, members)
    stop(lab.procs["Watch"])
    first, _ = pub.publish(1, members, ttl=480)
    second, _ = pub.publish(2, members, ttl=500)
    # No publication, issue, renewal or re-enrollment after bootstrap.
    (pub.signer / "signer.pk8").unlink()
    (root / "Watch-lab-credentials.json").unlink()
    store = root / "F"
    evidence, feed = root / "f-runtime", root / "public"
    for path in (evidence, feed):
        path.mkdir(mode=0o700)
    pin = feed / "public.key"
    pin.write_bytes((pub.signer / "public.key").read_bytes())
    record = feed / "current.signed"
    record.write_bytes(first.read_bytes())
    config = dict(core=lab.core, verifier=str(pub.cli), network=lab.network,
                  ip=lab.ip["F"], rpc=lab.rpc["F"], relay=LOOP, port=int(lab.url["D"].split(":")[-1]))
    path = root / "publisher.json"
    path.write_text(json.dumps(config))
    install_public(config, store, "F", feed)
    original = pin.read_bytes()
    for role, value in (("E", original), ("F", b"unregistered")):
        pin.write_bytes(value)
        try:
            install_public(config, store, role, feed)
        except ValueError:
            continue
        raise AssertionError("an existing store accepted a different contact or key")
    pin.write_bytes(original)
    record.write_bytes(second.read_bytes())
    install_public(config, store, "F", feed)
    install_public(config, store, "F", feed)
    record.write_bytes(first.read_bytes())
    try:
        install_public(config, store, "F", feed)
    except subprocess.CalledProcessError:
        pass
    else:
        raise AssertionError("accepted stale approved set")
    record.write_bytes(second.read_bytes())
    check(not (store / "signer.pk8").exists(), "publisher received signing capability")
    pub.call("init", root / "E", lab.network, "E", pin, second)
    shared(lab)
    lab.launch_apps()
    lab.start("E", ["D"], member_file=root / "E/members.json", outbound_only=True)
    cmd = [sys.executable, "-IB", ROOT / "deploy/peer/admission_guard.py",
           path, store, evidence, "--contact", "F"]
    if os.geteuid() == 0:
        # The provisioned service must not run as root.
        lab.spawn("F", cmd, ET_NETWORK_SECRET=lab.secret, ET_LOCAL_PRIVATE_KEY=lab.keys["F"])
    else:
        for name, value in (("network", lab.secret), ("identity", lab.keys["F"])):
            (feed / name).write_text(value)
            (feed / name).chmod(0o600)
        lab.spawn("F", [*cmd, "--provisioned"], CREDENTIALS_DIRECTORY=str(feed))
    wait_for("F ready", lambda: (evidence / "state.json").exists(), 10)
    check(pub.observe("F")["version"] == pub.observe("E")["version"] == 2, "publisher versions differ")

    def cold():
        for role in members:
            lab.start(role, ["D"], credential=pub.credentials[role], outbound_only=True)

    cold()
    lab.verify("E/F baseline", "PublicServer_D", 50)
    stop(lab.procs["E"])
    check(lab.procs["E"].poll() is not None and lab.procs["Watch"].poll() is not None,
          "primary still present")
    lab.verify("only F retained", "PublicServer_D", 30)
    cold()
    start = time.monotonic()
    result = lab.verify("both cold, F only", "PublicServer_D", 55)
    results = {result["request_id"]: result["sampled_at"]}
    samples = set(results.values())
    since = time.monotonic()
    while time.monotonic() - since < 120:
        time.sleep(3)
        state = json.loads((evidence / "state.json").read_bytes())
        check(lab.procs["F"].poll() is None and state["version"] == 2 and
              0 <= time.time() - state["observed_unix"] <= 6, "publisher stale")
        check(not lab.ask("D", "credential", "list")["credentials"], "relay held credentials")
        check(lab.path_ready("PublicServer_D"), "lost route before sample")
        item = lab.query()
        check("hostname" in item and item["request_id"] not in results and item["sampled_at"] not in samples
              and lab.path_ready("PublicServer_D"), "unavailable or reused result")
        results[item["request_id"]] = item["sampled_at"]
        samples.add(item["sampled_at"])
    for file in ("go.jsonl", "rust.jsonl"):
        rows = [r for r in map(json.loads, (root / file).read_text().splitlines()) if r["request_id"] in results]
        check(len(rows) == len(results) and {r["request_id"]: r["sampled_at"] for r in rows} == results,
              "missing or duplicate observation")
    check(len(results) >= 20, "insufficient observations")
    print("F only", len(results), "verified samples", round(time.monotonic() - since, 2),
          "seconds, first in", round(since - start, 2), flush=True)
    lab.verify("last read with F", "PublicServer_D")
    stop(lab.procs["F"])
    check(not (evidence / "state.json").exists(), "publisher marker remains")


if __name__ == "__main__":
    with ExitStack() as stack:
        trial(Lab(stack, Path(stack.enter_context(tempfile.TemporaryDirectory()))))
