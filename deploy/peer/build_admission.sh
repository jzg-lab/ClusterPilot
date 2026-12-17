#!/bin/bash
# Add the signed public-set checks to an existing links installation.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
mkdir -m 700 "$1"
stage="$1"
bash deploy/peer/build_links.sh "$stage/links" --rust-only
source deploy/peer/rust-build.sh
mkdir "$stage/A" "$stage/B"
cp_build_binaries node-rs linux "$stage/A" clusterpilot-membership clusterpilot-admission-guard clusterpilot-admission-monitor clusterpilot-admission-maintenance
cp_build_binaries node-rs linux "$stage/B" clusterpilot-admission-source clusterpilot-admission-maintenance
for node in A B; do
  cp "$stage/links/linux/clusterpilot-links" "$stage/$node/"
done
cp deploy/peer/clusterpilot-admission-monitor.service deploy/peer/clusterpilot-admission-publisher.service.in "$stage/A/"
cp deploy/peer/clusterpilot-admission-source.service "$stage/B/"
for node in A B; do
  (cd "$stage/$node" && shasum -a 256 * > SHA256SUMS)
  chmod 0644 "$stage/$node/SHA256SUMS"
done
