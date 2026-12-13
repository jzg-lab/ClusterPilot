#!/bin/bash
# Build the Linux gateway and read-only receipt projection. No front-end assets.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
mkdir -m 700 "$1"
stage="$1"
cp deploy/peer/{current_receipts.py,device_status.py,link_gateway.py,read-status.service.in} "$stage/"
(
  cd deploy/web
  CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -trimpath -buildvcs=false -mod=readonly \
    -ldflags '-s -w' -o "$stage/clusterpilot-web" .
)
(cd "$stage" && export LC_ALL=C && shasum -a 256 * > SHA256SUMS)
