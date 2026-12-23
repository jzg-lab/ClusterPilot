#!/bin/bash
# Time-limited outbound service agents. The gateway is built separately.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
stage="$1"
mkdir -m 755 "$stage"
for name in install.py members.json clusterpilot-inventory.service.in summary.socket.in summary@.service.in; do
  install -m 644 "deploy/peer/inventory/$name" "$stage/$name"
done
install -m 644 scripts/service_summary.py "$stage/service_summary.py"
(cd deploy/web && CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -mod=readonly -trimpath -buildvcs=false -ldflags="-s -w" -o "$stage/clusterpilot-inventory" ./cmd/clusterpilot-inventory)
(cd "$stage" && shasum -a 256 clusterpilot-inventory install.py members.json clusterpilot-inventory.service.in summary.socket.in summary@.service.in service_summary.py > SHA256SUMS)
