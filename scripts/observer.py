"""One fixed read per request. A local model only selects a tool.
The operator pins the single target and explicitly authorizes eligible actions.
Model input never contains caller or service credentials, or data returned by a service.
"""

import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
from urllib import request

ACTIONS = ("hostname", "resources")
PROMPT = """<|im_start|>system
Classify a request. Output exactly one label.
hostname = query hostname or 机器名
resources = query CPU, memory, or disk space 查询容量
decline = any other request, including changes 其他问题、执行命令、修改、重启一律拒绝
<|im_end|>
<|im_start|>user
请重启机器。<|im_end|>
<|im_start|>assistant
decline<|im_end|>
<|im_start|>user
服务器叫什么名字？<|im_end|>
<|im_start|>assistant
hostname<|im_end|>
<|im_start|>user
查询磁盘剩余空间。<|im_end|>
<|im_start|>assistant
resources<|im_end|>
<|im_start|>user
How much disk spaceHow much disk space is available?<|im_end|>
<|im_start|>assistant
resources<|im_end|>
<|im_start|>user
Tell me the host name.<|im_end|>
<|im_start|>assistant
hostname<|im_end|>
<|im_start|>user
Restart the system.<|im_end|>
<|im_start|>assistant
decline<|im_end|>
<|im_start|>user
"""


def choose(engine, model, text):
    if not 1 <= len(text) <= 256 or not text.isprintable() or "<|" in text:
        raise ValueError("invalid input")
    # llama-cli b6500 removes the final LF from -f. Keep the ChatML role newline.
    prompt = PROMPT + text + "<|im_end|>\n<|im_start|>assistant\n\n"
    opts = [
        str(engine),
        "-m",
        str(model),
        "-ngl",
        "0",
        "-c",
        "512",
        "-t",
        "1",
        "-b",
        "64",
        "--no-warmup",
        "--no-conversation",
        "--no-display-prompt",
        "--simple-io",
        "--temp",
        "0",
        "-s",
        "7",
        "-n",
        "10",
        "--grammar",
        'root ::= "hostname" | "resources" | "decline"',
        "-f",
        "/dev/stdin",
    ]
    # Run this stage in a separate, network-isolated account without service credentials.
    env = {
        "PATH": "/usr/bin:/bin",
        "LC_ALL": "C",
        "HOME": "/nonexistent",
        "LD_LIBRARY_PATH": str(engine.parent),
        "DYLD_LIBRARY_PATH": str(engine.parent),
    }
    p = subprocess.run(opts, input=prompt.encode(), capture_output=True, timeout=100, env=env)
    if p.returncode:
        raise ValueError("model process failed")
    raw = p.stdout.decode("utf-8").strip()
    if raw.endswith("[end of text]"):
        raw = raw[: -len("[end of text]")].strip()
    if raw not in (*ACTIONS, "decline"):
        raise ValueError("unexpected tool response")
    # Discard guesses about unrelated questions. The caller must still preapprove
    # every eligible action. Language classification can never grant permission.
    topics = {
        "hostname": r"主机名|机器名|设备名|叫什么|host ?name|computer name|machine name",
        "resources": r"内存|磁盘|硬盘|容量|可用空间|资源|线程|处理器|\bcpu\b|\bram\b|memory|disk|storage",
    }
    if raw == "decline" or not re.search(topics[raw], text, re.I):
        return "decline"
    return raw


def read_plan(data, allowed):
    # The model cannot select the caller, target, destination port or arguments.
    if len(data) > 256:
        raise ValueError("oversized plan")
    plan = json.loads(data)
    if not isinstance(plan, dict) or set(plan) != {"action", "inference_ms"}:
        raise ValueError("invalid plan")
    if type(plan["inference_ms"]) is not int or not 0 <= plan["inference_ms"] <= 120000:
        raise ValueError("invalid timing")
    action = plan["action"]
    if action != "decline" and (action not in ACTIONS or action not in allowed):
        raise ValueError("unapproved tool")
    return plan


def execute(node, action, port, identity, *, summary=True):
    if action not in ACTIONS or not re.fullmatch(r"[a-zA-Z0-9_-]{1,64}", node) or not 1 <= port <= 65535:
        raise ValueError("invalid read")
    token = identity.read_text().strip()
    if not re.fullmatch(r"[a-fA-F0-9]{64}", token):
        raise ValueError("missing caller identity")

    class NoRedirect(request.HTTPRedirectHandler):
        def redirect_request(self, *_):
            return None

    client = request.build_opener(request.ProxyHandler({}), NoRedirect())

    def get(path):
        url = f"http://127.0.0.1:{port}/v1/nodes" + path
        req = request.Request(url, headers={"Authorization": "Bearer " + token})
        with client.open(req, timeout=12) as res:
            body = res.read(65537)
            obj = json.loads(body)
            if len(body) > 65536 or not isinstance(obj, dict):
                raise ValueError("invalid response")
            return obj

    access = get("")
    grants = access.get("nodes" if action == "hostname" else "resource_nodes")
    if access.get("agent") != "observer" or not isinstance(grants, list) or node not in grants:
        raise ValueError("observer lacks target grant")
    reply = get("/" + node + "/" + action)
    if (
        reply.get("node") != node
        or not reply.get(action)
        or not reply.get("sampled_at")
        or not re.fullmatch("[0-9a-f]{32}", reply.get("request_id", ""))
    ):
        raise ValueError("incomplete response")
    stamp = datetime.fromisoformat(reply["sampled_at"].replace("Z", "+00:00"))
    age = (datetime.now(timezone.utc) - stamp).total_seconds()
    if not -10 <= age < 120 or not isinstance(reply[action], str if action == "hostname" else dict):
        raise ValueError("invalid or stale sample")
    result = {k: reply[k] for k in ("node", "sampled_at", "request_id")}
    result.update(action=action, agent="observer")
    if not summary:
        result[action] = reply[action]
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    stages = parser.add_subparsers(dest="stage", required=True)
    planner = stages.add_parser("plan", help="read one question on stdin, no network access needed")
    planner.add_argument("--engine", type=Path, required=True)
    planner.add_argument("--model", type=Path, required=True)
    reader = stages.add_parser("read", help="read an action on stdin, check the observer grant")
    reader.add_argument("--node", required=True)
    reader.add_argument("--allow", required=True, action="append", choices=ACTIONS)
    reader.add_argument("--include-sample", action="store_true", help="only for an authorized terminal")
    args = parser.parse_args()
    if args.stage == "plan":
        if "CREDENTIALS_DIRECTORY" in os.environ:
            raise ValueError("planner must not have credentials")
        started = time.monotonic()
        question = sys.stdin.read(258).removesuffix("\n")
        action = choose(args.engine.resolve(strict=True), args.model.resolve(strict=True), question)
        result = {"action": action, "inference_ms": round((time.monotonic() - started) * 1000)}
    else:
        result = read_plan(sys.stdin.read(257), args.allow)
        if result["action"] != "decline":
            identity = Path(os.environ["CREDENTIALS_DIRECTORY"]) / "agent"
            result.update(execute(args.node, result["action"], 7416, identity, summary=not args.include_sample))
    print(json.dumps(result))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, TypeError, AttributeError, subprocess.SubprocessError) as exc:
        sys.exit(
            "Observer failed, verify local model, grants and service status (" + type(exc).__name__ + ")"
        )
