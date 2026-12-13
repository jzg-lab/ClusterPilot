#!/bin/bash
set -euo pipefail
state="$HOME/.clusterpilot-ui"
mkdir -p "$state"
chmod 700 "$state"
target=$(cat "$state/target")
opts=(-o StrictHostKeyChecking=yes -o BatchMode=yes -o ConnectTimeout=10)
if [[ -f "$state/identity" ]]; then opts+=(-o IdentitiesOnly=yes -i "$(cat "$state/identity")"); fi
sock="$state/tunnel"
if ! ssh "${opts[@]}" -S "$sock" -O check "$target" >/dev/null 2>&1; then
  ssh "${opts[@]}" -o ExitOnForwardFailure=yes -o ServerAliveInterval=30 -o ServerAliveCountMax=3 -S "$sock" -M -fNT -L 127.0.0.1:7412:127.0.0.1:7412 "$target"
fi
view=""
if [[ "${1:-}" == "--model" ]]; then view="?view=model"; fi
if [[ "${1:-}" == "--chat" ]]; then view="?view=chat"; fi
umask 077
entry=$(mktemp "$state/entry.XXXXXX")
trap 'rm -f "$entry"' EXIT
ssh "${opts[@]}" -S "$sock" "$target" 'cat /etc/clusterpilot/ui.token' | python3 -c '
import re, sys
token = sys.stdin.read().strip()
if not re.fullmatch("[0-9a-f]{64}", token):
    raise SystemExit("无法读取页面登录凭据")
print("<meta charset=utf-8><meta name=referrer content=no-referrer><meta http-equiv=refresh content=\"0;url=http://127.0.0.1:7412/" + sys.argv[1] + "#" + token + "\">")
' "$view" > "$entry"
mv -f "$entry" "$state/open.html"
open "$state/open.html"
