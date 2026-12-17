#!/usr/bin/env bash
# Build every default Rust product binary without enabling isolated lab features.
set -euo pipefail
cd "$(dirname "$0")/.."

host="$(rustc -vV | sed -n 's/^host: //p')"
case "$host" in
  *apple-darwin*) strip_target=mac ;;
  *linux*) strip_target=linux ;;
  *) printf 'unsupported host target for release stripping: %s\n' "$host" >&2; exit 2 ;;
esac
# Select the binaries for this invocation from source, never from an old
# release directory that may also contain experimental or retired tools.
for crate in node-rs web-rs; do
  target_dir="${CARGO_TARGET_DIR:-$PWD/$crate/target}"
  names=()
  if [[ "$crate" == node-rs ]]; then names+=(clusterpilot-node); fi
  for source in "$crate"/src/bin/*.rs; do
    name="${source##*/}"
    names+=("${name%.rs}")
  done
  options=()
  executables=()
  for name in "${names[@]}"; do
    options+=(--bin "$name")
    executables+=("$target_dir/release/$name")
  done
  CARGO_PROFILE_RELEASE_STRIP=none cargo build --locked --release \
    --manifest-path "$crate/Cargo.toml" --target-dir "$target_dir" "${options[@]}"
  bash scripts/strip_rust_binary.sh "$strip_target" "${executables[@]}"
done
