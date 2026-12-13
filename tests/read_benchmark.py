"""Bounded loopback comparison of the original read-only node and the Rust target.

Requires two locally built release binaries. Each trial has its own log and a
disposable TLS identity shared by both versions. No real clients or devices.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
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

from easytier_lab import LOOP, LocalTLS, check


def run(root, exe, language, token, ctx, clients, count, fresh):
    with socket.socket() as s:
        s.bind((LOOP, 0))
        port = s.getsockname()[1]
    log = root / ("audit-" + secrets.token_hex(6) + ".jsonl")
    config = root / "node.json"
    config.write_text(
        json.dumps(
            dict(
                listen=f"{LOOP}:{port}",
                token_file="token",
                cert_file="cert",
                key_file="key",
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

    def client(size):
        samples = []
        ids = []
        conn = LocalTLS("benchmark.invalid", port, context=ctx, timeout=8)
        try:
            for _ in range(size):
                key = secrets.token_hex(16)
                ids.append(key)
                headers = {
                    "X-Request-ID": key,
                    "X-ClusterPilot-Deadline-Ms": str(int(time.time() * 1000) + 8000),
                    "Authorization": "Bearer " + token,
                }
                if fresh:
                    headers["Connection"] = "close"
                tick = time.perf_counter()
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
            results = list(pool.map(client, [count // clients] * clients))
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
            tick = time.perf_counter()
            p.terminate()
            _, status, usage = os.wait4(p.pid, 0)
            p.returncode = os.waitstatus_to_exitcode(status)
            shutdown = (time.perf_counter() - tick) * 1000
    peak = usage.ru_maxrss / (1024 if sys.platform == "darwin" else 1)
    return dict(
        lang=language,
        clients=clients,
        fresh_tls=fresh,
        n=len(samples),
        errors=0,
        p50=round(statistics.median(samples), 3),
        p95=round(samples[math.ceil(len(samples) * 0.95) - 1], 3),
        requests_per_s=round(len(samples) / elapsed, 1),
        idle_kib=rss,
        peak_kib=round(peak),
        cpu_ms=round((usage.ru_stime + usage.ru_utime) * 1000, 1),
        startup_ms=round(startup, 2),
        shutdown_ms=round(shutdown, 2),
    )


def benchmark(go, rust, repeats):
    with TemporaryDirectory() as temp:
        root = Path(temp)
        token = secrets.token_hex(32)
        (root / "token").write_text(token)
        subprocess.run(
            [
                "openssl",
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-days",
                "1",
                "-subj",
                "/CN=benchmark.invalid",
                "-addext",
                "subjectAltName=DNS:benchmark.invalid",
                "-keyout",
                "key",
                "-out",
                "cert",
            ],
            cwd=root,
            capture_output=True,
            check=True,
        )
        ctx = ssl.create_default_context(cafile=str(root / "cert"))
        ctx.minimum_version = ssl.TLSVersion.TLSv1_2
        ctx.maximum_version = ssl.TLSVersion.TLSv1_2
        all_rows = []
        for trial in range(repeats):
            for clients, count, fresh in ((1, 400, False), (4, 800, False), (1, 80, True)):
                pair = [("Go", go), ("Rust", rust)]
                for name, binary in reversed(pair) if trial % 2 else pair:
                    all_rows.append(run(root, binary, name, token, ctx, clients, count, fresh))
                    print(json.dumps(all_rows[-1]), flush=True)
        for lang, clients, fresh in sorted({(r["lang"], r["clients"], r["fresh_tls"]) for r in all_rows}):
            rows = [
                r for r in all_rows if (r["lang"], r["clients"], r["fresh_tls"]) == (lang, clients, fresh)
            ]
            metrics = {
                k: round(statistics.median(r[k] for r in rows), 3)
                for k in rows[0]
                if k not in {"lang", "clients", "fresh_tls"}
            }
            print("median", lang, clients, "new" if fresh else "reuse", json.dumps(metrics))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--go", type=Path, required=True)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--repeats", type=int, choices=range(1, 7), default=4)
    args = parser.parse_args()
    benchmark(args.go.resolve(strict=True), args.rust.resolve(strict=True), args.repeats)
