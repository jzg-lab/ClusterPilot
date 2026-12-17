#!/bin/bash
# Historical reconstruction only. Build the r3/web3 pair for A.
# Credentials and machine settings stay on A.
set -euo pipefail
cd "$(dirname "$0")/../.."
if (( $# != 1 )) || [[ "$1" != /* ]]; then
  echo "usage: bash deploy/peer/build_project_legacy.sh /new/absolute/staging/path" >&2
  exit 2
fi
mkdir -m 700 "$1"
release="$1/20261213-r3"
site="$1/20261213-web3"
mkdir -p "$release/ui/static" "$site/public/static"
npm run build --prefix ui
npm run build:web --prefix ui
cp ui/{index.html,style.css} "$release/ui/"
cp ui/static/{app,scene}.js "$release/ui/static/"
cp deploy/peer/{release,owner_view,project_release,check_owner}.py pi/clusterpilot.ts scripts/peer_report.py "$release/"
cp deploy/web/clusterpilot-web.service "$site/"
cp ui/web-dist/{index.html,style.css} "$site/public/"
cp ui/web-dist/static/{app,scene}.js "$site/public/static/"
source deploy/peer/rust-build.sh
cp_build_binaries node-rs linux "$release" clusterpilot
cp_build_binaries web-rs linux "$release" clusterpilot-ui clusterpilot-receipts
cp_build_binaries web-rs linux "$site" clusterpilot-web
python3 -B - "$release" "$site" <<'PY'
import hashlib
from pathlib import Path
import sys
for arg in sys.argv[1:]:
    root = Path(arg)
    files = [p for p in sorted(root.rglob("*")) if p.is_file()]
    with (root / "SHA256SUMS").open("x") as out:
        for path in files:
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            print(digest, " "+path.relative_to(root).as_posix(), file=out)
    print(root.name, len(files), "files")
PY
