#!/bin/bash
# Build r4 from this checkout. Never copy local settings, owner files or signing keys.
set -euo pipefail
cd "$(dirname "$0")/../.."
if (( $# != 1 )) || [[ "$1" != /* ]]; then
  printf 'usage: bash deploy/peer/build_continuity.sh /new/absolute/staging/path\n' >&2
  exit 2
fi
mkdir -m 700 "$1"
name=20261213-r4
a="$1/A/$name"
b="$1/B/$name"
c="$1/C/$name"
web="$1/A/20261213-web4"
mkdir -p "$a/ui/static" "$web/public/static" "$b" "$c"
npm run build --prefix ui
npm run build:web --prefix ui
cp ui/{index.html,style.css,server.py,pi_chat.py,pi_config.py,peer_history.py} "$a/ui/"
cp ui/static/{app,scene}.js "$a/ui/static/"
cp deploy/peer/{owner_view,check_owner}.py pi/clusterpilot.ts "$a/"
cp deploy/web/clusterpilot-web.service "$web/"
cp ui/web-dist/{index.html,style.css} "$web/public/"
cp ui/web-dist/static/{app,scene}.js "$web/public/static/"
for root in "$a" "$b" "$c"; do
  cp deploy/peer/{release,continuity}.py scripts/peer_report.py "$root/"
done
CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -trimpath -buildvcs=false -mod=readonly -ldflags '-s -w' -o "$a/clusterpilot" .
cp "$a/clusterpilot" "$b/"
(cd deploy/web && CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -trimpath -buildvcs=false -mod=readonly -ldflags '-s -w' -o "$web/clusterpilot-web" .)
target_dir="${CARGO_TARGET_DIR:-$PWD/node-rs/target}"
cargo build --locked --release --target-dir "$target_dir" --manifest-path node-rs/Cargo.toml --target x86_64-unknown-linux-musl --bin clusterpilot-node
cp "$target_dir/x86_64-unknown-linux-musl/release/clusterpilot-node" "$c/"
cp "$c/clusterpilot-node" "$b/"
python3 -B - "$a" "$web" "$b" "$c" <<'PY'
import hashlib
from pathlib import Path
import sys
for arg in sys.argv[1:]:
    root = Path(arg)
    files = [p for p in sorted(root.rglob("*")) if p.is_file()]
    with (root / "SHA256SUMS").open("x") as out:
        for path in files:
            print(hashlib.sha256(path.read_bytes()).hexdigest(), " "+path.relative_to(root).as_posix(), file=out)
    print(root.parent.name, root.name, len(files), "files")
PY
