#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Keep generated fixtures, test identities and the current checkout separate.
target="${CARGO_TARGET_DIR:-$PWD/node-rs/target}"
cargo build --quiet --locked --manifest-path node-rs/Cargo.toml \
  --bin clusterpilot --bin clusterpilot-node --example replay_answers --example live_answer
"$target/debug/examples/replay_answers" | node tests/check_answers.mjs
python3 -B tests/read_contract.py "$target/debug/clusterpilot" "$target/debug/clusterpilot-node" |
  "$target/debug/examples/live_answer" | node tests/check_live_answer.mjs
