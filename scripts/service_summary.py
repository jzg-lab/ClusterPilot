"""Read only approved local service summaries for the lab or device publisher.

The socket-activated collector reads its fixed grant and accepts no arguments from the peer. The lab supplies an isolated mapping.
Only the selected rows and coverage leave this process.
"""
import hashlib
import json
import os
import socket
from pathlib import Path
import re
import subprocess
import sys
import time
from collections import defaultdict

NAME = re.compile(r"[A-Za-z0-9@._:-]{1,96}")
UNIT = re.compile(r"(?:[A-Za-z0-9@._:-]|\\x[0-9a-fA-F]{2})+\.service")
LIMIT = 512
_deadline = None


def read(command):
    timeout = min(4, _deadline - time.monotonic()) if _deadline is not None else 4
    if timeout <= 0:
        raise TimeoutError("collector deadline")
    result = subprocess.run(command, check=True, capture_output=True, timeout=timeout,
                            env={"PATH": "/usr/bin:/bin", "LANG": "C.UTF-8"})
    if len(result.stdout) > 1024 * 1024:
        raise ValueError("source too large")
    return result.stdout.decode()


def units(registered):
    rows = json.loads(read(["/usr/bin/systemctl", "list-units", "--all", "--type=service",
                            "--output=json", "--no-pager"]))
    seen = set()
    for row in rows:
        name = row["unit"]
        # Each socket activation has a new transient instance name.
        if row["load"] != "loaded" or name.startswith(("clusterpilot-services@", "clusterpilot-containers@")):
            continue
        if not UNIT.fullmatch(name) or len(name) > 96 or name in seen:
            raise ValueError("unsupported service identity")
        seen.add(name)
        active, sub = row["active"], row["sub"]
        running = active == "active" and sub == "running"
        state = "running" if running else "exited" if sub == "exited" else (
            active if active in {"failed", "inactive"} else "other")
        yield dict(source="systemd", scope="system", role=name, identity=registered.get(name),
                   instances=1, running=int(running), state=state)


def live_units(registered):
    rows = list(units(registered))
    # Only a single invocation can inherit an unregistered unit's answer.
    active = {r["role"]: r for r in rows if r["running"] and not r["identity"]}
    if active and len(active) <= LIMIT:
        try:
            output = read(["/usr/bin/systemctl", "show", "--no-pager",
                           "--property=Id,InvocationID", "--", *active])
            for block in output.strip().split("\n\n"):
                fields = dict(line.split("=", 1) for line in block.splitlines())
                invocation = fields.get("InvocationID", "")
                row = active.get(fields.get("Id"))
                if row and re.fullmatch("[0-9a-f]{32}", invocation) and int(invocation, 16):
                    row["identity"] = "run-" + hashlib.sha256(invocation.encode()).hexdigest()[:32]
        except (OSError, subprocess.SubprocessError, ValueError):
            pass  # The status is still useful. No durable binding without an identity.
    return rows


def compose(registered, live=False, standalone=False):
    template = ('[{{json .ID}},{{json (.Label "com.docker.compose.project")}},'
                '{{json (.Label "com.docker.compose.service")}},{{json .State}}]')
    if standalone:
        template = template[:-1] + ',{{json .Names}}]'
    args = [] if standalone else ["--filter", "label=com.docker.compose.project"]
    output = read(["/usr/bin/docker", "--host", "unix:///var/run/docker.sock",
                   "container", "ls", "--all", "--no-trunc", *args, "--format", template])
    groups = defaultdict(list)
    seen = set()
    for line in output.splitlines():
        if standalone:
            cid, scope, role, state, name = json.loads(line)
            if scope or role:
                continue
            scope, role = "docker", name
        else:
            cid, scope, role, state = json.loads(line)
        if not re.fullmatch("[a-f0-9]{64}", cid) or cid in seen:
            raise ValueError("invalid instance")
        if not NAME.fullmatch(scope) or not NAME.fullmatch(role):
            raise ValueError("ambiguous deployment")
        seen.add(cid)
        match = registered.get(cid, {})
        identity = match.get("deployment") if (match.get("scope"), match.get("role")) == (scope, role) else None
        groups[scope, role].append((identity, state, cid))
    for (scope, role), copies in sorted(groups.items()):
        # If even one instance does not match the operator's independent
        # registration, the whole observation is only a hint.
        identities = {item[0] for item in copies}
        identity = next(iter(identities)) if len(identities) == 1 else None
        if live and not identity:
            # Never inherit an answer across replacement by name alone.
            instances = "".join(sorted(c[2] for c in copies)).encode()
            identity = "batch-" + hashlib.sha256(instances).hexdigest()[:32]
        running = sum(s == "running" for _, s, _ in copies)
        state = "running" if running else "exited" if all(s == "exited" for _, s, _ in copies) else "other"
        yield dict(source="docker" if standalone else "compose", scope=scope, role=role, identity=identity,
                   instances=len(copies), running=running, state=state)


def collect(grant, live=False):
    sources = grant["sources"]
    if (not int(time.time()) < grant["until"] or not sources or len(set(sources)) != len(sources)
            or set(sources) - {"compose", "systemd", "docker"}
            or not live and sources != ["compose", "systemd"]):
        raise ValueError("expired or unsupported scope")
    items, coverage = [], []
    readers = {"compose": lambda: compose(grant.get("registered", {}), live),
               "systemd": lambda: (live_units if live else units)(grant.get("registered_units", {})),
               "docker": lambda: compose({}, True, True)}
    groups = None
    for key in sources:
        if grant.get("container_socket") and live and key in {"compose","docker"}:
            # Only after collecting the independent system source. A slow
            # Docker daemon must not invalidate the machine's systemd list.
            if groups is None:
                try:
                    groups = container_summary()
                except (OSError, ValueError, TypeError):
                    groups = {}
            readers[key] = lambda: groups[key]
        get = readers[key]
        try:
            rows = list(get())
            if len(rows) + len(items) > LIMIT:
                raise ValueError("scope exceeds lab limit")
            coverage.append(dict(source=key, ok=True, count=len(rows)))
            items.extend(rows)
        except (ValueError, OSError, subprocess.SubprocessError, TypeError, KeyError):
            coverage.append(dict(source=key, ok=False, count=0))
    observed = int(time.time())
    if observed >= grant["until"]:
        raise ValueError("expired")
    return dict(profile=grant["source"], observed=observed, items=items, coverage=coverage)


def container_summary():
    with socket.socket(socket.AF_UNIX) as caller:
        caller.settimeout(4.5)
        caller.connect("/run/clusterpilot-containers.sock")
        with caller.makefile("rb") as stream:
            raw = stream.read(262145)
    if len(raw) > 262144:
        raise ValueError("oversized container list")
    result = json.loads(raw)
    if not isinstance(result, dict):
        raise ValueError("invalid container list")
    return result


def serve_once(containers=False):
    global _deadline
    _deadline = time.monotonic() + (4 if containers else 5.5)
    folder = os.environ.get("CREDENTIALS_DIRECTORY")
    path = Path(folder) / "scope" if folder else Path("/etc/clusterpilot/service-inventory.json")
    grant = json.loads(path.read_text())
    if not int(time.time()) < grant["until"] <= int(time.time()) + 7 * 86400:
        raise ValueError("expired or invalid grant")
    if containers:
        if not folder or not grant.get("container_socket"):
            raise ValueError("container lists disabled")
        # No input is read from the socket. Only the two approved fixed
        # docker list formats run here. Never forward a raw container ID.
        filtered = {key: value for key, value in grant.items() if key != "container_socket"}
        filtered["sources"] = [s for s in grant["sources"] if s in {"compose", "docker"}]
        report = collect(dict(filtered, source=grant["profile"]), live=True)
        result = {c["source"]: [r for r in report["items"] if r["source"] == c["source"]]
                  for c in report["coverage"] if c["ok"]}
        data = json.dumps(result).encode()
    else:
        data = json.dumps(collect(dict(grant, source=grant["profile"]), live=True)).encode()
    if len(data) > 262144 or int(time.time()) >= grant["until"]:
        raise ValueError("expired or oversized summary")
    sys.stdout.buffer.write(data)


if __name__ == "__main__" and sys.argv[1:] == ["--collect"] and "GRANT" not in globals():
    serve_once()
elif __name__ == "__main__" and sys.argv[1:] == ["--containers"] and "GRANT" not in globals():
    serve_once(containers=True)
elif __name__ == "__main__":
    grant = globals().get("GRANT") or json.load(sys.stdin)
    print(json.dumps(collect(grant)))
