#!/usr/bin/env bash
# Build isolated Rust standby connector executables for Linux and macOS.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
mkdir -m 700 "$1"
stage="$1"
mkdir "$stage/linux" "$stage/mac"
source deploy/peer/rust-build.sh
cp_build_binaries web-rs linux "$stage/linux" clusterpilot-standby
cp_build_binaries web-rs mac "$stage/mac" clusterpilot-standby
for platform in linux mac; do
  (cd "$stage/$platform" && shasum -a 256 clusterpilot-standby > SHA256SUMS)
done
