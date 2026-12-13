"""Start the isolated browser fixture and run the desktop/mobile checks."""

import os
from pathlib import Path
import subprocess
import sys

root = Path(__file__).resolve().parents[1]
with subprocess.Popen(
    [sys.executable, "-B", "tests/ui_fixture.py"], cwd=root, stdout=subprocess.PIPE, text=True
) as fixture:
    try:
        url = fixture.stdout.readline().strip()
        if not url.startswith("http://127.0.0.1:"):
            raise RuntimeError("Local fixture did not start")
        subprocess.run(
            ["node", "tests/check_ui.cjs"],
            cwd=root,
            check=True,
            timeout=110,
            env={**os.environ, "CP_UI_HTTP": url, "CP_UI_FIXTURE": "1"},
        )
    finally:
        fixture.terminate()
