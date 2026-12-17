#!/bin/bash
# Build on a trusted workstation. Only the explicit runtime allowlist is shipped.
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ $# -ne 4 || $3 != /* || $4 != /* ]]; then
  printf '%s\n' 'usage: bash deploy/node/build.sh linux-amd64|darwin-arm64 SERIAL /private/signing.seed /new/output' >&2
  exit 2
fi
: "${EASYTIER_BIN:?directory containing the approved EasyTier binaries}"
platform=$1
serial=$2
signer=$3
out=$4
case "$platform" in
  linux-amd64) target=x86_64-unknown-linux-musl; sums=deploy/node/linux-amd64.sha256; strip_target=linux ;;
  darwin-arm64) target=aarch64-apple-darwin; sums=deploy/peer/mac-easytier.sha256.in; strip_target=mac ;;
  *) echo 'unsupported target' >&2; exit 2 ;;
esac
source deploy/peer/rust-build.sh
cp_configure_zig_musl "$target"
[[ "$serial" =~ ^[1-9][0-9]*$ && -f "$signer" && ! -e "$out" ]]
umask 077
mkdir -m 700 "$out"
dir="$out/clusterpilot-node"
mkdir -m 700 "$dir"
cp "$EASYTIER_BIN/easytier-core" "$EASYTIER_BIN/easytier-cli" "$dir/"
(cd "$dir" && shasum -a 256 -c "$OLDPWD/$sums")
targetDir="${CARGO_TARGET_DIR:-$PWD/node-rs/target/node-package}"
CARGO_PROFILE_RELEASE_STRIP=none cargo build --manifest-path node-rs/Cargo.toml --target-dir "$targetDir" --locked --release --bin clusterpilot-network --bin cpilot --target "$target"
cp "$targetDir/$target/release/"{clusterpilot-network,cpilot} "$dir/"
bash scripts/strip_rust_binary.sh "$strip_target" "$dir/clusterpilot-network" "$dir/cpilot"
chmod 700 "$dir"/{cpilot,clusterpilot-network,easytier-core,easytier-cli}
cp deploy/node/GUIDE.txt "$dir/"
{
    printf '%s\n' 'EasyTier v2.6.4 (unmodified official core and CLI), LGPL-3.0.' \
        'Upstream release and corresponding source https://github.com/EasyTier/EasyTier/releases/tag/v2.6.4' \
        'Source https://github.com/EasyTier/EasyTier/archive/refs/tags/v2.6.4.tar.gz' ''
    cat deploy/node/EasyTier.LICENSE deploy/node/GPL-3.0.LICENSE
} > "$dir/NOTICE.txt"
CARGO_PROFILE_RELEASE_STRIP=none cargo build --locked --release --manifest-path node-rs/Cargo.toml --target-dir "$targetDir" --bin cpilot --bin clusterpilot-pack
# Host tools never ship. Leave the Cargo cache untouched.
"$targetDir/release/cpilot" sign-release "$dir" "$signer" "$serial" "$platform" | tee "$out/verification.json"
archive="ClusterPilot-Node-$platform-$serial.tar.gz"
pin=$(sed -n 's/.*"pin":"\([a-f0-9]\{64\}\)".*/\1/p' "$out/verification.json")
"$targetDir/release/clusterpilot-pack" "$dir" "$pin" "$platform" "$serial" "$out/$archive"
(cd "$out" && shasum -a 256 "$archive" | tee SHA256SUMS)
