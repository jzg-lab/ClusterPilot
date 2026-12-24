#!/bin/bash
# Shared by the downloaded workspace and the source launcher.
set -euo pipefail
umask 077
bin="$1"
checkout="$2"
if [[ "$checkout" != /* || ! -d "$checkout/.git" ]]; then
  echo '请指定带独立 .git 目录的工作树绝对路径。' >&2
  exit 1
fi
if [[ "$(cd "$checkout" && pwd -P)" != "$checkout" ]]; then
  echo '请使用规范的工作树绝对路径，不含符号链接或末尾斜杠。' >&2
  exit 1
fi
fingerprint="$(printf '%s' "$checkout" | shasum -a 256 | cut -d' ' -f1)"
root="${CLUSTERPILOT_CHECKOUT_HOME:-$HOME/Library/Application Support/ClusterPilot/LocalProjects}"
mkdir -p "$root"
workspace="$root/$fingerprint"
"$bin" pilot local "$workspace" "$checkout" >/dev/null
echo "本机项目 · $checkout" >&2
echo "认知工作区 · $workspace" >&2
echo '只读本机 Git 引用。按 Control+C 退出，认知和任务记录保留。' >&2
exec "$bin" pilot serve "$workspace" 0
