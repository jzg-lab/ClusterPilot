#!/bin/bash
# Historical r9 reconstruction only. Build the Linux gateway and receipt projection.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
mkdir -m 700 "$1"
stage="$1"
cp deploy/peer/{current_receipts.py,link_gateway.py,read-status.service.in} "$stage/"
source deploy/peer/rust-build.sh
cp_build_binaries node-rs linux "$stage" clusterpilot-device-status
cp_build_binaries web-rs linux "$stage" clusterpilot-web
(cd "$stage" && export LC_ALL=C && shasum -a 256 * > SHA256SUMS)
