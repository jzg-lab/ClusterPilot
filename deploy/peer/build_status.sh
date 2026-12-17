#!/usr/bin/env bash
# Independent read-only projection for a device authority installation.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
source deploy/peer/rust-build.sh
mkdir -m 700 "$1"
cp_build_binaries node-rs linux "$1" clusterpilot-device-status
install -m 644 deploy/peer/read-status.service.in "$1/"
(cd "$1" && LC_ALL=C shasum -a 256 * > SHA256SUMS)
