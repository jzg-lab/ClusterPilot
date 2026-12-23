"""Run only inside a disposable x86_64 Linux guest with the staged trial.
Use the on-demand collector and a test CA. No production identities.
--serve starts only the loopback fixture for an external gateway exercise.
The supervisor reads its temporary UI credential directly from the fixture
directory and sends EOF on stdin to shut the fixture down.
"""
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
import time

from local_tls import make_identity


def run(stage, tmp, serve=False):
    ui_port = 7412 if serve else 17412
    processes = []

    def start(cmd, port, **env):
        p = subprocess.Popen(cmd, cwd=tmp, env=dict(os.environ, **env))
        processes.append(p)
        for _ in range(150):
            if p.poll() is not None:
                raise RuntimeError("trial process failed")
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=1):
                    return p
            except OSError:
                time.sleep(.1)
        raise RuntimeError("trial did not start")

    def write(name, value):
        path = tmp / name
        path.write_text(json.dumps(value) if isinstance(value, dict) else value)
        path.chmod(0o600)
        return str(path)

    def request(status):
        c = http.client.HTTPConnection("127.0.0.1", ui_port, timeout=18)
        try:
            c.request("POST", "/api/services", '{"node":"C"}', {
                "Origin": f"http://127.0.0.1:{ui_port}", "Content-Type": "application/json",
                "Authorization": "Bearer " + ui_secret})
            reply = c.getresponse()
            body = json.loads(reply.read())
            if reply.status != status:
                raise RuntimeError((reply.status, body.get("error")))
            return body
        finally:
            c.close()

    cert, key, ca = make_identity(tmp, "trial.invalid")
    until = int(time.time()) + (1800 if serve else 600)
    peer = write("node.token", secrets.token_hex(32))
    agent = write("agent.token", secrets.token_hex(32))
    ui_secret = secrets.token_hex(32)
    caller = dict(source="A", agent="controller", token_file=peer, require_deadline=True,
                  read_resources=True, service_inventory=dict(profile="trialC", until=until, sources=["systemd"]))
    node = dict(listen="127.0.0.1:17409", audit_file=str(tmp / "node.log"), version=1,
                cert_file=str(cert), key_file=str(key), callers=[caller], node="C")
    actor = dict(token_file=agent, resource_nodes=["C"], service_nodes={"C": until})
    controller = dict(source="A", listen="127.0.0.1:17410", audit_file=str(tmp / "controller.log"),
                      policy_version=1, agents={"management": actor},
                      nodes={"C": dict(endpoint="https://trial.invalid:17409",
                                       private_ip="127.0.0.1", ca_file=str(ca), token_file=peer)})

    def target():
        return start([stage / "target/clusterpilot-node", write("node.json", node)], 17409)

    def source():
        return start([stage / "A/clusterpilot", "controller", write("controller.json", controller)], 17410)

    try:
        device, hub = target(), source()
        start([stage / "A/clusterpilot-ui"], ui_port, CLUSTERPILOT_UI_PORT=str(ui_port),
              CLUSTERPILOT_UI_TOKEN_FILE=write("ui.token", ui_secret), CLUSTERPILOT_CONTROLLER_PORT="17410",
              CLUSTERPILOT_AGENT_TOKEN_FILE=agent, PI_CODING_AGENT_DIR=str(tmp / "agent"))
        if serve:
            print("ready", tmp, until, flush=True)
            sys.stdin.readline()
            return
        received = request(200)
        count = len(received["services"]["items"])
        assert count and len(json.dumps(received)) > 4096
        for name in ("controller.log", "node.log"):
            log = json.loads((tmp / name).read_text().splitlines()[-1])
            assert log["request_id"] == received["request_id"] and "services" not in log
        out = subprocess.run([stage / "web/clusterpilot-services", "C", "trialC", str(until), tmp],
                             input=json.dumps(dict(receipt=received))+'\n{"owner":"workspace"}\n',
                             cwd=stage / "web", text=True, capture_output=True, check=True, timeout=60)
        result, view = map(json.loads, out.stdout.splitlines())
        assert result["task"] == received["request_id"] and len(view["discovery"]["items"]) == count
        print("systemd", count, "receipt", result["task"][:8], "review", result["verified"], result["checked"])
        device.terminate()
        device.wait(timeout=10)
        del caller["service_inventory"]
        node["version"] += 1
        target()
        request(403)
        print("target withdrawn: 403")
        hub.terminate()
        hub.wait(timeout=10)
        del actor["service_nodes"]
        controller["policy_version"] += 1
        source()
        before = (tmp / "node.log").stat().st_size
        request(403)
        assert (tmp / "node.log").stat().st_size == before
        print("source withdrawn: 403 without target call")
    finally:
        for p in processes:
            if p.poll() is None:
                p.terminate()
                p.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(Path.cwd(), Path(directory), sys.argv[1:] == ["--serve"])
