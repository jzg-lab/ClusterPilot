#!/bin/bash
# Historical r6 reconstruction only. Build one identical release for both Linux amd64 callers.
set -euo pipefail
cd "$(dirname "$0")/../.."
if (( $# != 1 )) || [[ "$1" != /* ]]; then
  printf 'usage: bash deploy/peer/build_recovery_legacy.sh /new/absolute/staging/path\n' >&2
  exit 2
fi
mkdir -m 0755 "$1"
source deploy/peer/rust-build.sh
cp_build_binaries node-rs linux "$1" clusterpilot
cp deploy/peer/{release,recovery}.py "$1/"
(cd "$1" && shasum -a 256 clusterpilot recovery.py release.py > SHA256SUMS)
