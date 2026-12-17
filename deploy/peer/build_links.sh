#!/bin/bash
# Build the Rust network candidate. --rust-only remains accepted for callers
# that pinned the earlier spelling; legacy r8 packages use build_links_legacy.sh.
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ $# -lt 1 || $# -gt 2 || "$1" != /* || -e "$1" || -L "$1" || ( $# == 2 && "$2" != "--rust-only" ) ]]; then
  printf '%s\n' 'usage: bash deploy/peer/build_links.sh /new/absolute/staging/path [--rust-only]' >&2
  exit 2
fi
mkdir -m 700 "$1"
stage="$1"
mkdir "$stage"/{linux,mac,web}
cp deploy/peer/clusterpilot-links.service deploy/peer/clusterpilot-link-local.service "$stage/linux/"
cp ui/clusterpilot-peers.service ui/clusterpilot-peers.timer "$stage/linux/"
bash deploy/peer/build_standby.sh "$stage/standby"
source deploy/peer/rust-build.sh
cp_build_binaries web-rs linux "$stage/linux" clusterpilot-links clusterpilot-peer-snapshot
cp_build_binaries web-rs mac "$stage/mac" clusterpilot-links
cp_build_binaries web-rs linux "$stage/web" clusterpilot-web
for part in web linux mac; do
  (cd "$stage/$part" && export LC_ALL=C && shasum -a 256 * > SHA256SUMS)
done
