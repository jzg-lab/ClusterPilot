#!/bin/bash
# A only. Keep the existing web10 assets and both independent projections.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
stage="$1"
mkdir -m 700 "$stage"
cp deploy/peer/{current_receipts.py,link_gateway.py,exit-catalog.json} "$stage/"
(
  cd deploy/web
  export CGO_ENABLED=0 GOOS=linux GOARCH=amd64
  go build -trimpath -buildvcs=false -mod=readonly -ldflags '-s -w' -o "$stage/clusterpilot-web" .
)
(cd "$stage" && export LC_ALL=C && shasum -a 256 * > SHA256SUMS)
