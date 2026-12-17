#!/bin/bash
# Historical r10 reconstruction only. A-only gateway and publication feed.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
stage="$1"
mkdir -m 700 "$stage"
cp deploy/peer/{current_receipts.py,link_gateway.py,publication.service.in} "$stage/"
source deploy/peer/rust-build.sh
cp_build_binaries web-rs linux "$stage" clusterpilot-web clusterpilot-publication clusterpilot-provision
(cd "$stage" && export LC_ALL=C && shasum -a 256 * > SHA256SUMS)
