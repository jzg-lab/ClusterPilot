#!/bin/bash
# Build a local macOS workspace without distributing source or a model.
set -euo pipefail
umask 077
if [[ $# != 1 || $(uname -sm) != 'Darwin arm64' ]]; then
  echo '在 Apple Silicon Mac 上运行 bash scripts/package_workspace.sh 新输出目录' >&2
  exit 2
fi
mkdir "$1"
out=$(cd "$1" && pwd -P)
cd "$(dirname "$0")/.."
node ui/cognition/build.mjs
# Keep compiler diagnostics from embedding personal checkout and Cargo paths.
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home/build"$'\x1f'"--remap-path-prefix=$PWD=/src" \
CARGO_PROFILE_RELEASE_STRIP=symbols cargo rustc --locked --manifest-path node-rs/Cargo.toml \
  --release --example cognition_world -- --cfg clusterpilot_bundle
stage=$(mktemp -d "$out/.stage.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
root="$stage/ClusterPilot"
mkdir -p "$root/bin"
install -m 755 "${CARGO_TARGET_DIR:-node-rs/target}/release/examples/cognition_world" "$root/bin/clusterpilot"
install -m 644 deploy/workspace/使用说明.txt "$root/"
install -m 644 scripts/serve_checkout.sh "$root/bin/"
install -m 755 deploy/workspace/ClusterPilot.command deploy/workspace/打开本机项目.command "$root/"
archive=ClusterPilot-Workspace-darwin-arm64.tar.gz
COPYFILE_DISABLE=1 /usr/bin/tar --uid 0 --gid 0 --uname root --gname wheel \
  --no-xattrs --no-acls --no-fflags -czf "$out/$archive" -C "$stage" ClusterPilot
(cd "$out" && shasum -a 256 "$archive" | tee "$archive.sha256")
