#!/usr/bin/env bash
set -euo pipefail

zig="${CLUSTERPILOT_ZIG:-zig}"
args=()
found_target=0
while (($#)); do
  arg="$1"
  shift
  case "$arg" in
    --target=x86_64-unknown-linux-musl)
      args+=(--target=x86_64-linux-musl)
      found_target=1
      ;;
    --target)
      if (($#)) && [[ "$1" == x86_64-unknown-linux-musl ]]; then
        args+=(--target=x86_64-linux-musl)
        found_target=1
        shift
      else
        args+=("$arg")
      fi
      ;;
    *) args+=("$arg") ;;
  esac
done

if (( found_target == 0 )); then
  args=(--target=x86_64-linux-musl "${args[@]}")
fi
exec "$zig" cc "${args[@]}"
