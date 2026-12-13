#!/bin/bash
set -euo pipefail
state="$HOME/.clusterpilot-ui"
target=$(cat "$state/target")
opts=(-o StrictHostKeyChecking=yes -o BatchMode=yes -o ConnectTimeout=10)
if [[ -f "$state/identity" ]]; then opts+=(-o IdentitiesOnly=yes -i "$(cat "$state/identity")"); fi
exec ssh -t "${opts[@]}" -S "$state/tunnel" "$target" 'sudo -n -H -u cp-agent /opt/clusterpilot/bin/clusterpilot-agent'
