#!/bin/bash
# Use the primary checkout even when this launcher lives in a linked worktree.
set -euo pipefail
cd "$(dirname "$0")/../.."
common="$(git rev-parse --path-format=absolute --git-common-dir)"
if [[ "$common" != */.git || ! -f "${common%/.git}/node-rs/Cargo.toml" ]]; then
  echo '找不到 ClusterPilot 主工作树，请检查本机仓库。' >&2
  exit 1
fi
exec bash scripts/resource_pilot.sh --local "${common%/.git}" "$@"
