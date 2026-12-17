#!/bin/bash
# Rebuild the historical r8 admission package with its Python maintenance tools.
# New candidates must use build_admission.sh, which packages Rust executables.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
mkdir -m 700 "$1"
stage="$1"
bash deploy/peer/build_links_legacy.sh "$stage/links"
source deploy/peer/rust-build.sh
mkdir "$stage/A" "$stage/B"
cp_build_binaries node-rs linux "$stage/A" clusterpilot-membership
for node in A B; do
  cp deploy/peer/admission_source.py deploy/peer/admission_release.py \
    "$stage/links/linux/clusterpilot-links" "$stage/$node/"
done
cp deploy/peer/admission_monitor.py deploy/peer/admission_guard.py \
  deploy/peer/clusterpilot-admission-monitor.service \
  deploy/peer/clusterpilot-admission-publisher.service.in "$stage/A/"
cp deploy/peer/clusterpilot-admission-source.service "$stage/B/"
for node in A B; do
  (cd "$stage/$node" && shasum -a 256 * > SHA256SUMS)
done
