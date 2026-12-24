#!/bin/bash
# Stage a single-device Linux trial only. Never append these files to a
# previously verified web release or install credentials into a build.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
stage="$1"
mkdir -m 700 "$stage"
mkdir -p "$stage"/{target,A,web/public/static}
source deploy/peer/rust-build.sh
cp_build_binaries node-rs linux "$stage/target" clusterpilot-node
cp_build_binaries node-rs linux "$stage/A" clusterpilot
cp_build_binaries web-rs linux "$stage/A" clusterpilot-ui
cp_build_binaries node-rs linux "$stage/web" clusterpilot-cognition clusterpilot-services
install -m 644 scripts/service_summary.py deploy/peer/clusterpilot-services{.socket,@.service} "$stage/target/"
install -m 644 deploy/peer/clusterpilot-service-events.conf "$stage/A/"
npm run build:web --prefix ui -- --cognition
for name in index.html style.css static/app.js static/scene.js cognition.html static/cognition.css static/cognition.js static/terrain.bin; do
  install -m 644 "ui/web-dist/$name" "$stage/web/public/$name"
done
install -m 600 deploy/web/workspace/project.json "$stage/web/project.json"
(cd deploy/web && CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -mod=readonly -trimpath -buildvcs=false -ldflags="-s -w" -o "$stage/web/clusterpilot-web" .)
(cd "$stage" && find A target web -type f | LC_ALL=C sort | xargs shasum -a 256 > SHA256SUMS && shasum -a 256 -c SHA256SUMS)
