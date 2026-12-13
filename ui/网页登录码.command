#!/bin/bash
# Issue a short-lived code through the Mac's existing, pinned owner connection.
set -euo pipefail
state="$HOME/.clusterpilot-ui"
if [[ ! -s "$state/target" ]]; then
  printf '此 Mac 尚未配置 ClusterPilot 管理连接。\n' >&2
  exit 1
fi
target=$(cat "$state/target")
opts=(-o StrictHostKeyChecking=yes -o BatchMode=yes -o ConnectTimeout=12 -o ClearAllForwardings=yes -o ForwardAgent=no -T)
if [[ -f "$state/identity" ]]; then opts+=(-o IdentitiesOnly=yes -i "$(cat "$state/identity")"); fi
if ! code=$(ssh "${opts[@]}" "$target" '/opt/clusterpilot-web/clusterpilot-web issue') || ! [[ "$code" =~ ^[A-Z2-7]{4}-[A-Z2-7]{4}-[A-Z2-7]{4}$ ]]; then
  printf '无法取得登录码，请确认 A 的管理连接和网页入口可用。\n' >&2
  exit 1
fi
printf '\n  ClusterPilot    https://cluster.aglearn.ai/\n\n'
printf '  一次性登录码     %s\n\n' "$code"
unset code
printf '  5 分钟内有效，仅可使用一次。请只在上方网址输入。\n  重新获取会使上一枚未使用的登录码失效。\n'
if [[ -t 0 ]]; then
  printf '\n  按回车清除登录码并关闭此窗口。'
  read -r -t 300 _ || true
  printf '\033[2J\033[3J\033[H'
fi
