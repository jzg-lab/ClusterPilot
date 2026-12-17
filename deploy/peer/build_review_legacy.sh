#!/bin/bash
# Historical web11 reconstruction only. Keep web10 assets and independent projections.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
stage="$1"
mkdir -m 700 "$stage"
cp deploy/peer/{current_receipts.py,link_gateway.py,exit-catalog.json} "$stage/"
source deploy/peer/rust-build.sh
cp_build_binaries web-rs linux "$stage" clusterpilot-web
(cd "$stage" && export LC_ALL=C && shasum -a 256 * > SHA256SUMS)
