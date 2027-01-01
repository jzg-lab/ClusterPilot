#!/bin/bash
# Build the owner website for A. Only reviewed project facts enter this package.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
stage="$1"
mkdir -m 700 "$stage"
mkdir -m 755 "$stage/public" "$stage/public/static"
npm run build:web --prefix ui -- --cognition
for name in index.html style.css static/app.js static/scene.js cognition.html static/cognition.css static/cognition.js static/terrain.bin; do
  install -m 644 "ui/web-dist/$name" "$stage/public/$name"
done
for name in current_receipts.py link_gateway.py exit-catalog.json; do
  install -m 644 "deploy/peer/$name" "$stage/$name"
done
install -m 644 deploy/peer/inventory/members.json "$stage/members.json"
install -m 644 deploy/peer/inventory_release.py "$stage/inventory_release.py"
install -m 644 scripts/migrate_service_inventory.py "$stage/migrate_service_inventory.py"
install -m 644 node-rs/src/service_inventory/records.sql "$stage/records.sql"
install -m 600 deploy/web/workspace/project.json "$stage/project.json"
extra=()
if [[ "${stage##*/}" == 20261229-r28-admin || "${stage##*/}" == 20270101-r29-profiles ]]; then
  # A keeps its original v4 projection and inventory. Do not seed a new graph.
  git show 1a28c42b:deploy/web/workspace/project.json > "$stage/project.json"
  install -m 644 ui/server.py ui/pi_chat.py pi/clusterpilot.ts deploy/peer/web-admin.conf "$stage/"
  install -m 755 deploy/peer/web-agent.sh "$stage/"
  extra=(server.py pi_chat.py clusterpilot.ts web-admin.conf web-agent.sh)
fi
(cd deploy/web && CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -mod=readonly -trimpath -buildvcs=false -ldflags="-s -w" -o "$stage/clusterpilot-web" .)
source deploy/peer/rust-build.sh
cp_build_binaries node-rs linux "$stage" clusterpilot-cognition clusterpilot-services
(
  cd "$stage"
  shasum -a 256 clusterpilot-web clusterpilot-cognition clusterpilot-services members.json inventory_release.py migrate_service_inventory.py records.sql project.json link_gateway.py current_receipts.py exit-catalog.json \
    public/index.html public/style.css public/static/app.js public/static/scene.js \
    public/cognition.html public/static/cognition.css public/static/cognition.js public/static/terrain.bin ${extra[@]+"${extra[@]}"} > SHA256SUMS
)
