#!/bin/bash
# r8 changes only the existing read-only Rust target, on Linux amd64.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
target="${CARGO_TARGET_DIR:-$PWD/node-rs/target}"
cargo build --offline --locked --release --target-dir "$target" --manifest-path node-rs/Cargo.toml \
    --target x86_64-unknown-linux-musl --bin clusterpilot-node
mkdir -m 700 "$1"
cp deploy/peer/listener_release.py "$target/x86_64-unknown-linux-musl/release/clusterpilot-node" "$1/"
(cd "$1" && shasum -a 256 clusterpilot-node listener_release.py > SHA256SUMS)
