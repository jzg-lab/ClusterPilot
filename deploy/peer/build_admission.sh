#!/bin/bash
# Add the signed public-set checks to an existing links installation.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
mkdir -m 700 "$1"
stage="$1"
bash deploy/peer/build_links.sh "$stage/links"
cargo build --offline --locked --release --manifest-path node-rs/Cargo.toml --target x86_64-unknown-linux-musl --bin clusterpilot-membership
mkdir "$stage/A" "$stage/B"
cp node-rs/target/x86_64-unknown-linux-musl/release/clusterpilot-membership "$stage/A/"
for node in A B; do
  cp deploy/peer/admission_source.py deploy/peer/admission_release.py "$stage/links/linux/clusterpilot-links" "$stage/$node/"
done
cp deploy/peer/admission_{monitor,guard}.py deploy/peer/clusterpilot-admission-monitor.service deploy/peer/clusterpilot-admission-publisher.service.in "$stage/A/"
cp deploy/peer/clusterpilot-admission-source.service "$stage/B/"
for node in A B; do
  (cd "$stage/$node" && shasum -a 256 * > SHA256SUMS)
done
