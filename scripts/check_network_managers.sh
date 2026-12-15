#!/bin/bash
# Isolated only. No SSH, TUN, production secrets or UI dependencies.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${EASYTIER_BIN:?set EASYTIER_BIN to the official EasyTier directory}"
LAB_DIR="${CP_TEST_BUILD_DIR:-$PWD/node-rs/target/trials}"
mkdir -p "$LAB_DIR"
LAB_DIR=$(cd "$LAB_DIR" && pwd -P)
cargo build --locked --manifest-path node-rs/Cargo.toml --target-dir "$LAB_DIR" \
  --bin clusterpilot-network --bin clusterpilot-membership --bin clusterpilot-node
export CP_NETWORK="$LAB_DIR/debug/clusterpilot-network"
export CP_MEMBERSHIP="$LAB_DIR/debug/clusterpilot-membership"
export CP_RUST_NODE="$LAB_DIR/debug/clusterpilot-node"
export CP_CONTROLLER="$LAB_DIR/clusterpilot"
go build -o "$CP_CONTROLLER" .
export CP_LINKS="$LAB_DIR/clusterpilot-links"
(cd deploy/web && go build -o "$CP_LINKS" ./cmd/clusterpilot-links)
python3 -B tests/network_managers.py
python3 -B tests/network_publications.py
python3 -B tests/easytier_network.py --sync-via
