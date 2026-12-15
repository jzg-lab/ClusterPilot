#!/bin/bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
if [ -z "$(printenv EASYTIER_BIN)" ]; then
  printf 'Set EASYTIER_BIN to the official EasyTier binary directory.\n' >&2
  exit 2
fi
NETWORK_TMP="$(mktemp -d /tmp/clusterpilot-network-paths.XXXXXX)"
chmod 700 "$NETWORK_TMP"
trap 'rm -rf "$NETWORK_TMP"' EXIT
export CP_LINKS="$NETWORK_TMP/clusterpilot-links"
(
  cd deploy/web
  go build -o "$CP_LINKS" ./cmd/clusterpilot-links
)
python3 -B tests/easytier_roster_paths.py
printf 'Isolated roster path observations passed.\n'
