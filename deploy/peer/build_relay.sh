#!/usr/bin/env bash
# Build the Rust maintenance tool with pinned EasyTier 2.6.4 Linux amd64 binaries.
set -euo pipefail
cd "$(dirname "$0")/../.."
repo_root="$PWD"
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
: "${EASYTIER_LINUX_AMD64:?set this to the directory containing the verified Linux amd64 EasyTier binaries}"
[[ "$EASYTIER_LINUX_AMD64" == /* ]]
[[ -x "$EASYTIER_LINUX_AMD64/easytier-core" && -x "$EASYTIER_LINUX_AMD64/easytier-cli" ]]
(cd "$EASYTIER_LINUX_AMD64" && shasum -a 256 -c "$repo_root/deploy/node/linux-amd64.sha256")
mkdir -m 700 "$1"
stage="$1"
source deploy/peer/rust-build.sh
cp_build_binaries web-rs linux "$stage" clusterpilot-relay-maintenance
install -m 755 "$EASYTIER_LINUX_AMD64/easytier-core" "$stage/easytier-core"
install -m 755 "$EASYTIER_LINUX_AMD64/easytier-cli" "$stage/easytier-cli"
(cd "$stage" && shasum -a 256 -c "$repo_root/deploy/node/linux-amd64.sha256" && shasum -a 256 clusterpilot-relay-maintenance easytier-core easytier-cli > SHA256SUMS)
