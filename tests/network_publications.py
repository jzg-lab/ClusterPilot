"""Distinguish a saved decision from a real publisher's current runtime.

The two EasyTier instances remain separate and load only private local
snapshots. No caller receives the raw credential inventory or private keys.
"""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import secrets
import subprocess
import tempfile
import time

from easytier_lab import Lab, check, stop
from network_managers import Management


def trial(stack, root):
    ids = tuple("p" + secrets.token_hex(4) for _ in range(6))
    managers, publishers = ids[:3], ids[3:5]
    primary, spare = publishers
    member = ids[-1]
    lab = Lab(stack, root, nodes=ids, origin=managers[0], dest=member)
    group = Management(lab)
    for who in ids[:-1]:
        group.device(who)
    key = subprocess.run([os.environ["CP_LINKS"], "member-keygen"], check=True, cwd=root,
                         timeout=5, capture_output=True)
    now = int(time.time())
    public = json.loads(key.stdout)["pubkey"]
    group.device(member, credential=dict(id="credential-" + member, pubkey=public,
                                         created_at_unix=now, expiry_unix=now+600))
    group.bootstrap(ids, managers, publishers)
    for who in ids:
        group.start(who)
    group.converged(managers)
    group.call("publications", member, fail=True)
    group.call("publications", spare, fail=True)

    def observe(manager, expected):
        data = group.call("publications", manager)
        reports = data["publishers"]
        check(set(reports) == set(publishers) and data["head"] == group.head, "wrong publishers or version")
        check([reports[p]["status"] for p in publishers] == expected, "wrong runtime evidence " + str(reports))
        check(data["all_metadata_match"] == (expected == ["match", "match"]), "false overall match")
        check(not data["revocation_proven"] and not data["public_keys_verified_by_rpc"], "overstated evidence")
        check(not any(item in json.dumps(data) for item in
                      [public, lab.secret, *lab.ip.values(), *lab.url.values(), member]), "raw metadata exposed")
        return reports

    def start(who):
        # A controlled restart uses a fresh snapshot. During a roster
        # change, the old running process intentionally keeps its copy.
        path = root / (who + "-loaded.json")
        if who in lab.procs:
            stop(lab.procs[who])
        path.write_bytes((group.root / who / "members.json").read_bytes())
        lab.start(who, member_file=path)
        group.call("observer", who, lab.cli, str(lab.rpc[who]))

    observe(managers[0], ["unconfirmed", "unconfirmed"])
    start(primary)
    observe(managers[1], ["match", "unconfirmed"])
    start(spare)
    observe(managers[2], ["match", "match"])
    changed = group.call("draft", managers[0], "retire", member)
    group.approve(managers[0], changed)
    group.converged(managers)
    rows = observe(managers[2], ["mismatch", "mismatch"])
    check(all(v["file_matches"] and not v["runtime_metadata_matches"] for v in rows.values()),
          "saving the removal was mistaken for a runtime withdrawal")
    start(primary)
    observe(managers[1], ["match", "mismatch"])
    group.stop(primary)
    observe(managers[2], ["unconfirmed", "mismatch"])
    group.start(primary)
    start(spare)
    observe(managers[0], ["match", "match"])
    stop(lab.procs[spare])
    observe(managers[1], ["match", "unconfirmed"])
    print("live publishers: saved only, partial reload, missing listener, both reloaded, runtime lost",
          group.head["version"], group.head["digest"][:12], flush=True)


if __name__ == "__main__":
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="cp-publications-") as folder, ExitStack() as stack:
        trial(stack, Path(folder))
