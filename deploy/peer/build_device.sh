#!/bin/bash
# Linux amd64 controller + device services. All private material stays on its own host.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
mkdir -m 700 "$1"
stage="$1"
mkdir "$stage"/{A,B,C}
source deploy/peer/rust-build.sh
cp_build_binaries node-rs linux "$stage/A" \
  clusterpilot clusterpilot-device clusterpilot-device-publish clusterpilot-device-maintenance
cp "$stage/A/clusterpilot" "$stage/B/"
cp_build_binaries node-rs linux "$stage/C" clusterpilot-node
cp "$stage/C/clusterpilot-node" "$stage/B/"
cp deploy/peer/{device-renew.service.in,device-renew.timer} "$stage/A/"
for node in A B C; do
  if [[ "$node" != A ]]; then
    cp "$stage/A/clusterpilot-device" "$stage/$node/"
    cp "$stage/A/clusterpilot-device-maintenance" "$stage/$node/"
  fi
  (cd "$stage/$node" && LC_ALL=C shasum -a 256 * > SHA256SUMS)
done
