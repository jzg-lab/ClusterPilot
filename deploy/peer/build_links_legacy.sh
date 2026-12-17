#!/bin/bash
# Rebuild the historical r8 Go/Python package for reproducing its deployment.
# New candidates must use build_links.sh, which emits Rust binaries.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
mkdir -m 700 "$1"
stage="$1"
mkdir "$stage"/{linux,mac,web}
cp deploy/peer/clusterpilot-links.service deploy/peer/clusterpilot-link-local.service "$stage/linux/"
cp deploy/peer/link_release.py "$stage/linux/"
cp deploy/peer/link_mac.py "$stage/mac/"
cp deploy/peer/link_gateway.py "$stage/web/"
(
  cd deploy/web
  export CGO_ENABLED=0
  build_network_binary() {
    go build -trimpath -buildvcs=false -mod=readonly -ldflags '-s -w' -o "$1" "$2"
  }
  GOOS=linux GOARCH=amd64 build_network_binary "$stage/linux/clusterpilot-links" ./cmd/clusterpilot-links
  GOOS=darwin GOARCH=arm64 build_network_binary "$stage/mac/clusterpilot-links" ./cmd/clusterpilot-links
  GOOS=linux GOARCH=amd64 build_network_binary "$stage/web/clusterpilot-web" .
)
for part in web linux mac; do
  (cd "$stage/$part" && shasum -a 256 * > SHA256SUMS)
done
