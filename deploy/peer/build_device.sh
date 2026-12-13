#!/bin/bash
# Linux amd64 controller + device services. All private material stays on its own host.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" ]]
mkdir -m 700 "$1"
stage="$1"
mkdir "$stage"/{A,B,C}
CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -trimpath -buildvcs=false -mod=readonly -ldflags '-s -w' -o "$stage/A/clusterpilot" .
cp "$stage/A/clusterpilot" "$stage/B/"
target_dir="${CARGO_TARGET_DIR:-$PWD/node-rs/target}"
cargo build --offline --locked --release --target-dir "$target_dir" --manifest-path node-rs/Cargo.toml \
    --target x86_64-unknown-linux-musl --bin clusterpilot-node --bin clusterpilot-device
bin="$target_dir/x86_64-unknown-linux-musl/release"
cp deploy/peer/{current_receipts.py,device-renew.service.in,device-renew.timer} "$stage/A/"
for node in A B C; do
  cp deploy/peer/{release,device_release,device_publish}.py "$bin/clusterpilot-device" "$stage/$node/"
  if [[ "$node" != A ]]; then cp "$bin/clusterpilot-node" "$stage/$node/"; fi
  (cd "$stage/$node" && LC_ALL=C shasum -a 256 * > SHA256SUMS)
done
