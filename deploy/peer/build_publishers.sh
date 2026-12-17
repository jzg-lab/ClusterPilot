#!/usr/bin/env bash
# Optional on the signed-admission host. The gateway cannot provision a publisher.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]]
source deploy/peer/rust-build.sh
mkdir -m 700 "$1"
cp_build_binaries web-rs linux "$1" clusterpilot-publication clusterpilot-provision
install -m 644 deploy/peer/publication.service.in "$1/"
(cd "$1" && LC_ALL=C shasum -a 256 * > SHA256SUMS)
