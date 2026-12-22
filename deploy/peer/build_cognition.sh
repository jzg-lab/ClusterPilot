#!/bin/bash
# Build the owner website for A. Only reviewed project facts enter this package.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
stage="$1"
mkdir -m 700 "$stage"
mkdir -m 755 "$stage/public" "$stage/public/static"
npm run build:web --prefix ui -- --cognition
for name in index.html style.css static/app.js static/scene.js cognition.html static/cognition.css static/cognition.js; do
  install -m 644 "ui/web-dist/$name" "$stage/public/$name"
done
for name in current_receipts.py link_gateway.py exit-catalog.json; do
  install -m 644 "deploy/peer/$name" "$stage/$name"
done
install -m 600 docs/experiments/self-project/devices/project.json "$stage/project.json"
(cd deploy/web && CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -mod=readonly -trimpath -buildvcs=false -ldflags="-s -w" -o "$stage/clusterpilot-web" .)
source deploy/peer/rust-build.sh
cp_build_binaries node-rs linux "$stage" clusterpilot-cognition
(
  cd "$stage"
  shasum -a 256 clusterpilot-web clusterpilot-cognition project.json link_gateway.py current_receipts.py exit-catalog.json \
    public/index.html public/style.css public/static/app.js public/static/scene.js \
    public/cognition.html public/static/cognition.css public/static/cognition.js > SHA256SUMS
)
