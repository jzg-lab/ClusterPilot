#!/bin/bash
# A-only gateway, one-shot management handoff and restricted publication feed.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
stage="$1"
mkdir -m 700 "$stage"
cp deploy/peer/{current_receipts.py,link_gateway.py,publication.service.in} "$stage/"
(
  cd deploy/web
  export CGO_ENABLED=0 GOOS=linux GOARCH=amd64
  go build -trimpath -buildvcs=false -mod=readonly -ldflags '-s -w' -o "$stage/clusterpilot-web" .
  for name in clusterpilot-publication clusterpilot-provision; do
    go build -trimpath -buildvcs=false -mod=readonly -ldflags '-s -w' -o "$stage/$name" "./cmd/$name"
  done
)
(cd "$stage" && export LC_ALL=C && shasum -a 256 * > SHA256SUMS)
