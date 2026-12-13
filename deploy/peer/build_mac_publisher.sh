#!/bin/bash
# Apple Silicon package. The Keychain is used only by the installed executable.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $(uname -s) == Darwin && $(uname -m) == arm64 && $# == 1 && "$1" == /* && ! -e "$1" ]]
: "${EASYTIER_BIN:?use the approved EasyTier macOS arm64 distribution}"
stage="$1"
mkdir -m 700 "$stage"
for bin in easytier-core easytier-cli; do
  "$EASYTIER_BIN/$bin" --version | grep -q '2.6.4-8428a89d'
  cp "$EASYTIER_BIN/$bin" "$stage/$bin"
done
(cd "$stage" && shasum -a 256 -c "$OLDPWD/deploy/peer/mac-easytier.sha256.in")
target_dir="${CARGO_TARGET_DIR:-$PWD/node-rs/target}"
cargo build --offline --locked --release --target-dir "$target_dir" --manifest-path node-rs/Cargo.toml --bin clusterpilot-membership
cp "$target_dir/release/clusterpilot-membership" "$stage/"
cp deploy/peer/publisher_mac.py "$stage/"
(
  cd deploy/web
  CGO_ENABLED=1 go build -trimpath -buildvcs=false -mod=readonly -ldflags '-s -w' -o "$stage/clusterpilot-publisher" ./cmd/clusterpilot-publisher
)
(
  cd "$stage"
  codesign --force --sign - --identifier org.clusterpilot.publisher --timestamp=none clusterpilot-publisher
  codesign --verify --strict clusterpilot-publisher
  export LC_ALL=C
  shasum -a 256 * > SHA256SUMS
)
