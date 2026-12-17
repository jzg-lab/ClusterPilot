#!/usr/bin/env bash
# Strip one release executable using a tool that can handle its target format.
set -euo pipefail
if [[ $# -lt 2 ]]; then
  printf 'usage: %s mac|linux BINARY...\n' "$0" >&2
  exit 2
fi
target="$1"
shift
case "$target" in
  mac)
    for binary in "$@"; do /usr/bin/strip -S -x "$binary"; done
    ;;
  linux)
    clusterpilot_sysroot="$(rustc --print sysroot)"
    clusterpilot_host="$(rustc -vV | sed -n 's/^host: //p')"
    clusterpilot_objcopy="$clusterpilot_sysroot/lib/rustlib/$clusterpilot_host/bin/rust-objcopy"
    [[ -x "$clusterpilot_objcopy" ]]
    for binary in "$@"; do
      if [[ "$(uname -s)" == Darwin ]]; then
        DYLD_LIBRARY_PATH="$clusterpilot_sysroot/lib${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}" \
          "$clusterpilot_objcopy" --strip-all "$binary"
      else
        "$clusterpilot_objcopy" --strip-all "$binary"
      fi
    done
    ;;
  *)
    printf 'unknown Rust target family: %s\n' "$target" >&2
    exit 2
    ;;
esac
