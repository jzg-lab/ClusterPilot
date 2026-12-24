"""Open the local Rust workspace. A trusted, separate lab checkout is optional."""
import argparse
import os
from pathlib import Path
import re
import signal
import sys
import tempfile
import webbrowser


def lab_command(root, atlas, no_open):
    root = Path(root)
    launcher = root / "bench/lab.py"
    archive = root / "docs/experiments/clusterpilot"
    if not root.is_absolute() or not launcher.is_file() or not (archive / "scripts/cognition_dev.py").is_file() \
            or not (archive / "docs/experiments/benchmark/admin.py").is_file() \
            or not (root / "docs/experiments/host-split/runs").is_dir():
        raise SystemExit("CLUSTERPILOT_BRAIN_ROOT 必须指向可信的 OntoBraid 仓库绝对路径。取消此变量可只开工作区。")
    command = [sys.executable, "-B", str(launcher), "--studio" if atlas else "--workspace"]
    if no_open:
        command.append("--no-open")
    return command


def workspace(line, atlas):
    suffix = "" if atlas else r"#([a-f0-9]{32})"
    match = re.fullmatch(r"http://127\.0\.0\.1:([1-9][0-9]{0,4})/" + suffix, line)
    if not match or int(match[1]) > 65535:
        raise ValueError("本机工作区地址无效")
    return match[1], "" if atlas else match[2]


def launch(atlas, auto_open):
    # The atlas prints its sample summary before the loopback address.
    url = next((line.strip() for line in sys.stdin if line.startswith("http://127.0.0.1:")), "")
    if not url:
        raise SystemExit("未收到工作区地址，请检查内核是否启动。")
    workspace(url, atlas)
    if atlas:
        url += "?view=atlas"
    print("本机工作区已启动。按 Control+C 结束。", flush=True)
    # Keep the workspace key out of the browser command line.
    with tempfile.TemporaryDirectory(prefix="clusterpilot-dev-") as tmp:
        entry = Path(tmp) / "打开工作区.html"
        entry.write_text('<!doctype html><meta charset="utf-8"><meta name="referrer" content="no-referrer">'
                         f'<meta http-equiv="refresh" content="0;url={url}">', encoding="utf8")
        entry.chmod(0o600)
        if not auto_open or not webbrowser.open(entry.as_uri()):
            print("仅查看工作区（不含实验室）", url, flush=True)
        for _ in sys.stdin:
            pass


if __name__ == "__main__":
    def stop(*_):
        raise KeyboardInterrupt

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--atlas", action="store_true")
    parser.add_argument("--no-open", action="store_true")
    args = parser.parse_args()
    os.umask(0o077)
    root = os.environ.get("CLUSTERPILOT_BRAIN_ROOT")
    if root:
        # Only run a second checkout when the developer explicitly selected it.
        os.execv(sys.executable, lab_command(root, args.atlas, args.no_open))
    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGHUP, stop)
    try:
        launch(args.atlas, not args.no_open)
    except KeyboardInterrupt:
        pass
    except ValueError as error:
        raise SystemExit(str(error))
