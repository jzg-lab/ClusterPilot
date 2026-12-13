#!/bin/bash
# Static update on the exact web11 gateway. Keep a fixed asset allowlist.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
stage="$1"
npm run build:web --prefix ui
mkdir -m 700 "$stage"
mkdir -m 755 "$stage/public" "$stage/public/static"
for name in index.html style.css static/app.js static/scene.js; do
  install -m 644 "ui/web-dist/$name" "$stage/public/$name"
done
for name in current_receipts.py link_gateway.py exit-catalog.json; do
  install -m 644 "deploy/peer/$name" "$stage/$name"
done
(
  cd "$stage"
  shasum -a 256 current_receipts.py link_gateway.py exit-catalog.json \
    public/index.html public/style.css public/static/app.js public/static/scene.js > SHA256SUMS
)
