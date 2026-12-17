#!/bin/bash
# r8 contains the read-only Rust target and its Rust-only switcher, on Linux amd64.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
source deploy/peer/rust-build.sh
mkdir -m 700 "$1"
cp_build_binaries node-rs linux "$1" clusterpilot-node clusterpilot-listener-maintenance
(cd "$1" && shasum -a 256 clusterpilot-node clusterpilot-listener-maintenance > SHA256SUMS)
