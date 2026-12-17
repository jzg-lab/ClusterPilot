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
source deploy/peer/rust-build.sh
cp_build_binaries node-rs mac "$stage" clusterpilot-membership
cp_build_binaries web-rs mac "$stage" clusterpilot-publisher
(
  cd "$stage"
  codesign --force --sign - --identifier org.clusterpilot.publisher --timestamp=none clusterpilot-publisher
  codesign --verify --strict clusterpilot-publisher
  export LC_ALL=C
  shasum -a 256 * > SHA256SUMS
)
