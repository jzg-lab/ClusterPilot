"""Run the installed manager's renewal flow against a disposable signed quorum.

The test uses only loopback TCP, temporary private directories and short-lived
synthetic decisions. It does not start EasyTier or change any deployed network.
"""

from contextlib import ExitStack
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from easytier_lab import Lab, ROOT, check, stop
from network_managers import Management


def simultaneous(stack, root):
    names = ("north", "south", "west", "ordinary")
    managers = names[:3]
    lab = Lab(stack, root, nodes=names, origin=names[0], dest=names[1])
    group = Management(lab)
    for name in names:
        group.device(name)
    group.bootstrap(names, managers, ttl=3600)
    for name in names:
        group.start(name)
    parent = group.head
    digest = parent["digest"]
    group.call("auto-renew", names[3], "1", digest, fail=True)
    group.call("auto-renew", names[0], "2", digest, fail=True)
    group.call("auto-renew", names[0], "1", digest + "x", fail=True)
    running = []
    for name in managers:
        proc = subprocess.Popen([group.tool, "auto-renew", group.root / name, "1", digest],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        stack.callback(stop, proc)
        running.append(proc)
    outcomes = []
    for proc in running:
        out, err = proc.communicate(timeout=50)
        if proc.returncode:
            check(b"network operation rejected" in err and not out, "unexpected proposer error")
        else:
            outcomes.append(json.loads(out))
    # Simultaneous prepare rounds can preempt each other. If none completed,
    # retry against the same parent, never against a newly observed decision.
    if not outcomes:
        outcomes.append(group.call("auto-renew", names[0], "1", digest))
    group.head = outcomes[0]["decided"]
    check(group.head["version"] == 2 and all(r["decided"] == group.head for r in outcomes),
          "more than one automatic decision for this parent")
    check(sum(r["outcome"] == "committed" for r in outcomes) <= 1, "duplicate renewal attribution")
    group.converged(managers)
    for name in names:
        check(group.caught_up(name), "participant did not converge")
        plan = group.call("plan", name)
        check(plan["previous"] == digest and plan["expires_unix"] - plan["issued_unix"] == 604800,
              "renewal has a wrong parent or lifetime")
        for key in group.plan.keys() - {"version", "previous", "issued_unix", "expires_unix"}:
            check(group.plan[key] == plan[key], "automatic renewal changed " + key)
    group.call("auto-renew", names[0], "1", digest, fail=True)
    group.call("auto-renew", names[0], "2", group.head["digest"], fail=True)
    check(group.caught_up(names[0]), "stale request or early renewal advanced a new head")
    print("three concurrent managers converged at v2", group.head["digest"][:16],
          "outcomes", [r["outcome"] for r in outcomes], flush=True)


def main():
    network_tool = Path(os.environ.get("CP_NETWORK", ROOT / "node-rs/target/debug/clusterpilot-network")).resolve()
    check(network_tool.is_file(), "build clusterpilot-network first")
    with ExitStack() as stack, tempfile.TemporaryDirectory(prefix="cp-renewal-") as temp:
        root = Path(temp)
        # Lab only reads this path while constructing its shared fixture. This
        # control-plane test never launches EasyTier.
        os.environ.setdefault("EASYTIER_BIN", str(ROOT / "node-rs/target/debug"))
        nodes = ("renew1", "renew2", "renew3")
        lab = Lab(stack, root, nodes=nodes, origin=nodes[0], dest=nodes[1])
        group = Management(lab)
        for name in nodes:
            group.device(name)
        group.bootstrap(nodes, nodes, ttl=3600)
        app_root = root / "manager-app"
        (app_root / "device").mkdir(parents=True, mode=0o700)
        shutil.copytree(group.root / nodes[0], app_root / "device" / "network")
        binary_dir = app_root / "bin"
        binary_dir.mkdir(mode=0o700)
        (binary_dir / "clusterpilot-network").symlink_to(network_tool)

        env = os.environ.copy()
        env["CPILOT_RENEWAL_TEST_ROOT"] = str(app_root)
        operator = network_tool.with_name("cpilot")
        (binary_dir / "cpilot").symlink_to(operator)
        env.pop("CP_EXPECT_QUORUM", None)
        test_bin = ["cargo", "test", "--locked", "--manifest-path", "node-rs/Cargo.toml",
                    "--all-features", "--lib", "operator::renewal::tests::quorum", "--", "--ignored", "--exact"]
        subprocess.run(test_bin,
                       cwd=ROOT, env=env, check=True, timeout=180)

        # The first manager runs from its private app directory in the Rust
        # test. Start only the second manager here to avoid cloning a live key.
        group.start(nodes[1])
        env["CP_EXPECT_QUORUM"] = "1"
        subprocess.run(test_bin,
                       cwd=ROOT, env=env, check=True, timeout=180)
        status = group.call("status", nodes[1])
        check(status["head"]["version"] == 2, "online peer manager did not store renewed decision")
        print("minority renewal was blocked with backoff; two of three managers committed once", flush=True)
    with ExitStack() as stack, tempfile.TemporaryDirectory(prefix="cp-renewal-concurrent-") as temp:
        simultaneous(stack, Path(temp))


if __name__ == "__main__":
    main()
