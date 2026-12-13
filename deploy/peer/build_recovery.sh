#!/bin/bash
# Build r6, one identical release for both Linux amd64 caller machines, without any configuration.
set -euo pipefail
cd "$(dirname "$0")/../.."
if (( $# != 1 )) || [[ "$1" != /* ]]; then
  printf 'usage: bash deploy/peer/build_recovery.sh /new/absolute/staging/path\n' >&2
  exit 2
fi
mkdir -m 0755 "$1"
CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -trimpath -buildvcs=false -mod=readonly -ldflags '-s -w' -o "$1/clusterpilot" .
cp deploy/peer/{release,recovery}.py "$1/"
(cd "$1" && shasum -a 256 clusterpilot recovery.py release.py > SHA256SUMS)
