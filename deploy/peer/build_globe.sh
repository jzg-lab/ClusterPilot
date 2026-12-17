#!/bin/bash
# Rust web12 static update based on the verified web11 gateway. Keep a fixed allowlist.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
stage="$1"
snapshot="$(mktemp -d "${TMPDIR:-/tmp}/clusterpilot-globe-ui.XXXXXXXX")"
trap 'rm -rf -- "$snapshot"' EXIT
mkdir "$snapshot/ui"
rsync -a --exclude='/node_modules/' --exclude='/static/' --exclude='/web-dist/' \
  --exclude='/concept-dist/' --exclude='/preview.html' --exclude='/study/' ui/ "$snapshot/ui/"
ln -s "$PWD/ui/node_modules" "$snapshot/ui/node_modules"
npm run build:web --prefix "$snapshot/ui"
mkdir -m 700 "$stage"
mkdir -m 755 "$stage/public" "$stage/public/static"
for name in index.html style.css static/app.js static/scene.js; do
  install -m 644 "$snapshot/ui/web-dist/$name" "$stage/public/$name"
done
install -m 644 deploy/peer/exit-catalog.json "$stage/exit-catalog.json"
source deploy/peer/rust-build.sh
cp_build_binaries web-rs linux "$stage" clusterpilot-receipts clusterpilot-web-maintenance
(
  cd "$stage"
  shasum -a 256 clusterpilot-receipts clusterpilot-web-maintenance exit-catalog.json \
    public/index.html public/style.css public/static/app.js public/static/scene.js > SHA256SUMS
)
