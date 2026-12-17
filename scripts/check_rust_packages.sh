#!/usr/bin/env bash
# Cross-platform staging only. No installation, online signing or service changes.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# != 1 || "$1" != /* || -e "$1" || -L "$1" ]]; then
  echo 'usage: bash scripts/check_rust_packages.sh /absolute/new-directory' >&2
  exit 2
fi
: "${EASYTIER_LINUX_AMD64:?approved Linux x86_64 directory required}"
: "${EASYTIER_BIN:?approved macOS arm64 directory required}"
mkdir -m 700 "$1"
bash deploy/bootstrap/build.sh "$1/bootstrap"
for part in status publishers relay admission independent device listener mac_publisher globe project; do
  bash "deploy/peer/build_$part.sh" "$1/$part"
done
python3 -B tests/rust_packages.py "$1"
