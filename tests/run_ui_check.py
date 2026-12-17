"""Launch the isolated Rust UI backend and run the existing browser checks."""
import os
from pathlib import Path
import subprocess
import sys

root = Path(__file__).resolve().parents[1]
fixture = subprocess.Popen(
    [sys.executable, "-B", "tests/ui_fixture.py", "--rust", "--parent-pipe"],
    cwd=root,
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    text=True,
)
try:
    url = fixture.stdout.readline().strip()
    if not url.startswith("http://127.0.0.1:"):
        raise RuntimeError("Rust UI fixture did not start")
    subprocess.run(
        ["node", "tests/check_ui.cjs"],
        cwd=root,
        check=True,
        timeout=150,
        env={**os.environ, "CP_UI_HTTP": url, "CP_UI_FIXTURE": "1", "CP_UI_TOKEN": "local-demo-token-with-more-than-32-bytes"},
    )
finally:
    # EOF lets the fixture reap the Rust server and remove its temporary keys.
    # The pipe also closes if the browser runner exits unexpectedly.
    fixture.stdin.close()
    try:
        status = fixture.wait(timeout=8)
    except subprocess.TimeoutExpired:
        fixture.kill()
        fixture.wait(timeout=5)
        raise
    if status != 0 and sys.exc_info()[0] is None:
        raise RuntimeError("Rust UI fixture failed during shutdown")
