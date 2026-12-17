#!/usr/bin/env bash
# Offline material for the owner and independent executor. No target configuration.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
: "${EASYTIER_LINUX_AMD64:?set to the approved Linux amd64 EasyTier directory}"
[[ "$EASYTIER_LINUX_AMD64" == /* ]]
source deploy/peer/rust-build.sh
mkdir -m 700 "$1"
stage="$1"
cp_build_binaries node-rs linux "$stage" clusterpilot clusterpilot-prepare clusterpilot-bootstrap-install clusterpilot-node
mv "$stage/clusterpilot" "$stage/clusterpilot-executor"
install -m 644 deploy/bootstrap/clusterpilot-executor.service "$stage/"
install -m 755 "$EASYTIER_LINUX_AMD64/easytier-core" "$stage/"
(
  cd "$stage"
  grep '  easytier-core$' "$OLDPWD/deploy/node/linux-amd64.sha256" | shasum -a 256 -c -
  LC_ALL=C shasum -a 256 * > SHA256SUMS
)
