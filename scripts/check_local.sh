#!/bin/bash
# Every mode runs the Pi slow-client test and prepares a preview for job handoff.
# --network skips the browser and the standalone page builds.
# No remote SSH, runtime credentials or external model calls.
set -euo pipefail
cd "$(dirname "$0")/.."
case "$*" in
  "") ;;
  --mesh|--network) : "${EASYTIER_BIN:?set EASYTIER_BIN for the local isolated mesh}" ;;
  *) printf 'usage: %s [--mesh|--network]\n' "$0" >&2; exit 2 ;;
esac
# Load the same extension as TestSlowClients before starting any builds.
if ! node --input-type=module -e 'import "./pi/clusterpilot.ts"'; then
  printf 'Pi tests require Node.js 22.18+ and TypeBox. Run npm ci --prefix pi --ignore-scripts.\n' >&2
  exit 2
fi
node pi/test-admin.mjs
if [[ ! -f ui/node_modules/esbuild/package.json || ! -f ui/node_modules/three/LICENSE || ! -f ui/node_modules/lucide/LICENSE ]]; then
  printf 'Preview handoff tests require the UI build tools. Run npm ci --prefix ui --ignore-scripts.\n' >&2
  exit 2
fi
export PYTHONDONTWRITEBYTECODE=1
unset CP_PREVIEW_OUT CP_UI_HTTP
cargo fmt --manifest-path node-rs/Cargo.toml --check
cargo clippy --locked --manifest-path node-rs/Cargo.toml --all-features --all-targets -- -D warnings
cargo test --locked --manifest-path node-rs/Cargo.toml --all-features
bash scripts/check_answers.sh
cargo fmt --manifest-path web-rs/Cargo.toml --check
cargo clippy --locked --manifest-path web-rs/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path web-rs/Cargo.toml
bash scripts/build_rust.sh
go vet -tags peer ./...
go test -race -tags peer -count=1 ./...
python3 -B -m unittest discover -s scripts
unset CP_WEB_BROWSER
if [[ "${1:-}" != --network ]]; then
  python3 -B -m unittest discover -s ui
  npm run build --prefix ui
  npm run preview --prefix ui
  python3 -B tests/run_ui_check.py
  npm run concept --prefix ui
  node tests/check_concept.cjs
  npm run build:web --prefix ui
  cargo test --locked --manifest-path web-rs/Cargo.toml --lib browser_login -- --ignored --nocapture
  export CP_WEB_BROWSER=1
fi
(cd deploy/web && go mod verify && go vet ./... && go test -race -count=1 ./...)
# Keep experimental binaries separate from the normal node target.
LAB_DIR="${CP_TEST_BUILD_DIR:-$PWD/node-rs/target/trials}"
mkdir -p "$LAB_DIR"
LAB_DIR=$(cd "$LAB_DIR" && pwd -P)
if [[ "$LAB_DIR" == "$(cd node-rs/target && pwd -P)" ]]; then
  printf 'Choose a separate CP_TEST_BUILD_DIR for experimental features.\n' >&2
  exit 2
fi
cargo build --locked --manifest-path node-rs/Cargo.toml --target-dir "$LAB_DIR" --all-features --bins
export CP_CONTROLLER="$LAB_DIR/debug/clusterpilot"
export CP_RUST_NODE="$LAB_DIR/debug/clusterpilot-node"
export CP_NETWORK="$LAB_DIR/debug/clusterpilot-network"
cargo build --locked --manifest-path web-rs/Cargo.toml --bin clusterpilot-links --bin clusterpilot-peer-snapshot --bin clusterpilot-standby --bin clusterpilot-relay-maintenance
export CP_LINKS="${CARGO_TARGET_DIR:-$PWD/web-rs/target}/debug/clusterpilot-links"
export CP_MEMBERSHIP="$LAB_DIR/debug/clusterpilot-membership"
export CP_DEVICE="$LAB_DIR/debug/clusterpilot-device"
python3 -B tests/controller_transport.py "$CP_CONTROLLER"
python3 -B tests/controller_transport.py "$CP_CONTROLLER" --reuse
python3 -B tests/compat_membership.py "$CP_MEMBERSHIP"
python3 -B tests/admission_renewal.py
python3 -B tests/device_release_test.py
python3 -B tests/preview_handoff.py
python3 -B tests/preview_inventory.py
python3 -B tests/preview_transfer.py
python3 -B tests/preview_deadlines.py
if [[ "${1:-}" == --mesh || "${1:-}" == --network ]]; then
  for path_kind in direct relay; do
    python3 -B tests/controller_transport.py "$CP_CONTROLLER" --node "$CP_RUST_NODE" --path "$path_kind" --count 40
  done
  python3 -B tests/device_links.py
  python3 -B tests/device_window.py
  python3 -B tests/easytier_lab.py explicit
  python3 -B tests/retained_read.py
  python3 -B tests/retained_contact.py
  python3 -B tests/easytier_membership.py
  python3 -B tests/easytier_shared.py
  python3 -B tests/easytier_contact.py
  python3 -B tests/easytier_retirement.py
  if [[ "${1:-}" == --network ]]; then
    python3 -B tests/network_managers.py
    python3 -B tests/automatic_renewal.py
    python3 -B tests/easytier_network.py
    python3 -B tests/easytier_roster_paths.py
    python3 -B tests/network_publications.py
    python3 -B tests/easytier_rotation.py
    python3 -B tests/easytier_rotation.py --live-enrollment
    python3 -B tests/easytier_replacement.py
    python3 -B tests/easytier_retirement.py --warm
    python3 -B tests/easytier_independent.py
    (cd deploy/web && CP_PUBLISHER_LAB=1 go test -race -count=1 -run TestRealPublisherOffline ./cmd/clusterpilot-publisher)
  fi
  python3 -B tests/easytier_warm_failover.py
  python3 -B tests/easytier_guard.py
  python3 -B tests/preview_job.py
  python3 -B tests/easytier_removal.py
fi
if [[ "${1:-}" == --network ]]; then
  printf 'ClusterPilot backend and isolated network checks passed. Browser checks skipped.\n'
else
  printf 'ClusterPilot local checks passed.\n'
fi
