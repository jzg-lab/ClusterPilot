#!/bin/bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
if [ -z "$(printenv EASYTIER_BIN)" ]; then
  printf 'Set EASYTIER_BIN to the official EasyTier binary directory.\n' >&2
  exit 2
fi
cargo build --locked --manifest-path web-rs/Cargo.toml --bin clusterpilot-links
export CP_LINKS="${CARGO_TARGET_DIR:-$PWD/web-rs/target}/debug/clusterpilot-links"
python3 -B tests/easytier_roster_paths.py
printf 'Isolated roster path observations passed.\n'
