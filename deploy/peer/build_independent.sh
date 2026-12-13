#!/bin/bash
# F only. No mesh administrator identity, list, signer, or deployment-specific settings.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
mkdir -m 700 "$1"
stage="$1"
target_dir="${CARGO_TARGET_DIR:-$PWD/node-rs/target}"
cargo build --locked --offline --release --target-dir "$target_dir" --manifest-path node-rs/Cargo.toml \
    --target x86_64-unknown-linux-musl --bin clusterpilot-membership
cp deploy/peer/{admission_guard.py,independent-publisher.service.in} \
    "$target_dir/x86_64-unknown-linux-musl/release/clusterpilot-membership" "$stage/"
(cd "$stage" && export LC_ALL=C && shasum -a 256 * > SHA256SUMS)
