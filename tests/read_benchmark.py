"""Bounded loopback or isolated EasyTier comparison of the original read-only node and the Rust target.

Requires two locally built release binaries. Each trial has its own log and a
disposable TLS identity shared by both versions. No real clients or devices.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import json
import math
import os
from pathlib import Path
import secrets
import socket
import ssl
import statistics
import subprocess
import sys
from tempfile import TemporaryDirectory
import time

from easytier_lab import LOOP, Lab, LocalTLS, check, wait_for
from local_tls import make_identity


def linux_peak_kib(pid):
    # wait4 on Linux can include the Python runner's RSS before execve.
    # VmHWM belongs to the executable we are actually measuring.
    if sys.platform == "linux":
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmHWM:"):
                return int(line.split()[1])
        raise RuntimeError("missing process high-water mark")
    return None


def run(root, exe, language, token, ctx, clients, count, fresh, lab, interval_ms):
    if lab:
        port, client_port = lab.target, lab.forward
    else:
        with socket.socket() as s:
            s.bind((LOOP, 0))
            port = client_port = s.getsockname()[1]
    log = root / ("audit-" + secrets.token_hex(6) + ".jsonl")
    config = root / "node.json"
    config.write_text(
        json.dumps(
            dict(
                listen=f"{LOOP}:{port}",
                token_file="token",
                cert_file="test.pem",
                key_file="test.key",
                audit_file=str(log),
            )
        )
    )
    start = time.perf_counter()
    p = subprocess.Popen(
        [str(exe), "node", str(config)],
        cwd=root,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )

    def ready():
        check(p.poll() is None, "benchmark service exited")
        with socket.create_connection((LOOP, port), timeout=2):
            return True

    def client(size, measured=False):
        samples = []
        ids = []
        conn = LocalTLS("benchmark.invalid", client_port, context=ctx, timeout=8)
        next_start = 0
        try:
            for index in range(size):
                if fresh and interval_ms:
                    time.sleep(max(0, next_start-time.monotonic()))
                    next_start = time.monotonic() + interval_ms/1000
                key = secrets.token_hex(16)
                headers = {
                    "X-Request-ID": key,
                    "X-ClusterPilot-Deadline-Ms": str(int(time.time() * 1000) + 8000),
                    "Authorization": "Bearer " + token,
                }
                if fresh:
                    headers["Connection"] = "close"
                tick = time.perf_counter()
                # The first request of a pooled series also needs a handshake.
                # Make it explicit so only pre-send timeouts are counted here.
                # A failed request/response after this point must still abort.
                if conn.sock is None:
                    try:
                        conn.connect()
                    except TimeoutError:
                        # No request was sent. Count this trial as failed and
                        # probe the target's TLS listener separately, without
                        # repeating the missed request or sending any token.
                        conn.close()
                        probe = LocalTLS("benchmark.invalid", port, context=ctx, timeout=2)
                        try:
                            probe.connect()
                            print("handshake timeout, local TLS still up", language,
                                  "fresh" if fresh else "pooled",
                                  "measured" if measured else "warmup",
                                  index + 1, "of", size, flush=True)
                        finally:
                            probe.close()
                        continue
                ids.append(key)
                conn.request("GET", "/v1/hostname", headers=headers)
                response = conn.getresponse()
                row = json.loads(response.read())
                samples.append((time.perf_counter() - tick) * 1000)
                check(
                    response.status == 200
                    and row["request_id"] == key
                    and row["hostname"]
                    and row["sampled_at"],
                    "invalid benchmark response",
                )
                if fresh:
                    conn.close()
        finally:
            conn.close()
        return ids, samples

    try:
        while True:
            try:
                if ready():
                    break
            except OSError:
                check(time.perf_counter() - start < 6, "startup timeout")
                time.sleep(0.002)
        startup = (time.perf_counter() - start) * 1000
        rss = int(subprocess.check_output(["ps", "-p", str(p.pid), "-o", "rss="], text=True))
        warm, _ = client(10)
        with ThreadPoolExecutor(max_workers=clients) as pool:
            tick = time.perf_counter()
            results = list(pool.map(client, [count // clients] * clients, [True] * clients))
            elapsed = time.perf_counter() - tick
        ids = warm + [i for chunk, _ in results for i in chunk]
        samples = sorted(s for _, chunk in results for s in chunk)
        audit = list(map(json.loads, log.read_text().splitlines()))
        check(
            len(ids) == len(set(ids)) == len(audit)
            and {x["request_id"] for x in audit if x["result"] == "ok"} == set(ids),
            "benchmark audit mismatch",
        )
    finally:
        if p.poll() is None:
            high_water = linux_peak_kib(p.pid)
            tick = time.perf_counter()
            p.terminate()
            _, status, usage = os.wait4(p.pid, 0)
            p.returncode = os.waitstatus_to_exitcode(status)
            shutdown = (time.perf_counter() - tick) * 1000
    check(p.returncode in (0, -15) and samples, "unexpected service exit or no completed requests")
    peak = high_water or usage.ru_maxrss / (1024 if sys.platform == "darwin" else 1)
    return dict(
        lang=language,
        clients=clients,
        fresh_tls=fresh,
        n=len(samples),
        errors=count-len(samples),
        warmup_errors=10-len(warm),
        p50=round(statistics.median(samples), 3),
        p95=round(samples[math.ceil(len(samples) * 0.95) - 1], 3),
        requests_per_s=round(len(samples) / elapsed, 1),
        idle_kib=rss,
        peak_kib=round(peak),
        cpu_ms=round((usage.ru_stime + usage.ru_utime) * 1000, 1),
        startup_ms=round(startup, 2),
        shutdown_ms=round(shutdown, 2),
    )


def benchmark(go, rust, repeats, path, interval_ms=0):
    with ExitStack() as stack:
        temp = stack.enter_context(TemporaryDirectory())
        root = Path(temp)
        token = secrets.token_hex(32)
        (root / "token").write_text(token)
        _, _, ca = make_identity(root, "benchmark.invalid")
        ctx = ssl.create_default_context(cafile=str(ca))
        lab = None
        if path != "loopback":
            lab = Lab(stack, root, nodes=("Mac", "C", "B"))
            hop = "DIRECT" if path == "direct" else "B"
            begin = time.monotonic()
            if hop == "B":
                lab.start("B")
            lab.start("C", ["B"] if hop == "B" else [])
            lab.start("Mac", ["C" if hop == "DIRECT" else "B"])
            wait_for("benchmark path", lambda: lab.path_ready(hop))
            print("overlay ready", path, round((time.monotonic()-begin)*1000), "ms", flush=True)
            for role, proc in lab.procs.items():
                rss = int(subprocess.check_output(["ps", "-p", str(proc.pid), "-o", "rss="], text=True))
                print("overlay idle", role, rss, "KiB", flush=True)
        ctx.minimum_version = ssl.TLSVersion.TLSv1_2
        ctx.maximum_version = ssl.TLSVersion.TLSv1_2
        all_rows = []
        print("fresh connection minimum interval", interval_ms, "ms", flush=True)
        for trial in range(repeats):
            for clients, count, fresh in ((1, 400, False), (4, 800, False), (1, 80, True)):
                pair = [("Go", go), ("Rust", rust)]
                for name, binary in reversed(pair) if trial % 2 else pair:
                    try:
                        row = run(root, binary, name, token, ctx, clients, count, fresh, lab, interval_ms)
                    except Exception as error:
                        print("failed", path, trial + 1, name, clients,
                              "new" if fresh else "reuse", type(error).__name__, flush=True)
                        if lab:
                            print("path ready after failure", lab.path_ready(hop), flush=True)
                        raise
                    all_rows.append(row)
                    if lab:
                        check(lab.path_ready(hop), "path changed during run")
                    print(json.dumps(all_rows[-1]), flush=True)
        for lang, clients, fresh in sorted({(r["lang"], r["clients"], r["fresh_tls"]) for r in all_rows}):
            rows = [
                r for r in all_rows if (r["lang"], r["clients"], r["fresh_tls"]) == (lang, clients, fresh)
            ]
            metrics = {
                k: round(statistics.median(r[k] for r in rows), 3)
                for k in rows[0]
                if k not in {"lang", "clients", "fresh_tls", "errors", "warmup_errors"}
            }
            metrics["errors_total"] = sum(r["errors"] for r in rows)
            metrics["warmup_errors_total"] = sum(r["warmup_errors"] for r in rows)
            metrics["attempts_total"] = sum(r["errors"] + r["n"] for r in rows)
            print("median", path, lang, clients, "new" if fresh else "reuse", json.dumps(metrics))

        if lab:
            for role, proc in reversed(list(lab.procs.items())):
                check(proc.poll() is None, "overlay exited early")
                high_water = linux_peak_kib(proc.pid)
                start = time.monotonic()
                proc.terminate()
                _, status, usage = os.wait4(proc.pid, 0)
                proc.returncode = os.waitstatus_to_exitcode(status)
                print("overlay total", role, json.dumps(dict(
                    peak_kib=round(high_water or usage.ru_maxrss/(1024 if sys.platform == "darwin" else 1)),
                    cpu_ms=round((usage.ru_utime+usage.ru_stime)*1000, 1),
                    shutdown_ms=round((time.monotonic()-start)*1000, 2))), flush=True)
        check(not any(r["errors"] or r["warmup_errors"] for r in all_rows),
              "failed TLS attempts, results diagnostic only")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--go", type=Path, required=True)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--repeats", type=int, choices=range(1, 7), default=4)
    parser.add_argument("--path", choices=("loopback", "direct", "relay"), default="loopback")
    parser.add_argument("--new-interval-ms", type=int, default=0,
                        help="minimum start interval for fresh TLS only; default is unrestricted")
    args = parser.parse_args()
    if args.path != "loopback" and not os.environ.get("EASYTIER_BIN"):
        parser.error("set EASYTIER_BIN for isolated network tests")
    if not 0 <= args.new_interval_ms <= 1000:
        parser.error("--new-interval-ms must be between 0 and 1000")
    benchmark(args.go.resolve(strict=True), args.rust.resolve(strict=True), args.repeats,
              args.path, args.new_interval_ms)
