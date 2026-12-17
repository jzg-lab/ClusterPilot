#!/bin/bash
# F only. No mesh administrator identity, list, signer, or deployment-specific settings.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
mkdir -m 700 "$1"
stage="$1"
source deploy/peer/rust-build.sh
cp_build_binaries node-rs linux "$stage" clusterpilot-membership clusterpilot-admission-guard
cp deploy/peer/independent-publisher.service.in "$stage/"
(cd "$stage" && export LC_ALL=C && shasum -a 256 * > SHA256SUMS)
