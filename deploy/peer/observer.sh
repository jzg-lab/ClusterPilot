#!/bin/bash
# Run once on B, from a root-owned test bundle outside PrivateTmp.
# The selector has no credentials. The reader can reach only local IPv4.
set -euo pipefail
cd "$(dirname "$0")"
bundle=$(pwd -P)
if (( EUID != 0 )) || [[ ! "$bundle" =~ ^/opt/[a-zA-Z0-9._-]+$ ]]; then
  echo "Use a dedicated root-owned directory under /opt." >&2
  exit 2
fi
for item in "$bundle" "$bundle/observer.py" "$bundle/llama-cli" "$bundle/qwen.gguf"; do
  [[ ! -L "$item" && $(stat -c %u "$item") == 0 && $(stat -c %a "$item") =~ ^[0-7][0145][0145]$ ]]
done
case "$*" in
  plan|hostname|resources|both) ;;
  *) echo "usage: $0 plan | hostname | resources | both  < question.txt" >&2; exit 2 ;;
esac
common=(systemd-run --quiet --wait --collect --pipe -p DynamicUser=yes -p NoNewPrivileges=yes
  -p ProtectSystem=strict -p ProtectHome=yes -p PrivateTmp=yes -p PrivateDevices=yes
  -p ProtectControlGroups=yes -p ProtectKernelTunables=yes -p CapabilityBoundingSet=
  -p MemorySwapMax=0 -p CPUQuota=50% -p Nice=10 -p "WorkingDirectory=$bundle")
reader=(/usr/bin/python3 -IB "$bundle/observer.py")
plan=$("${common[@]}" -p PrivateNetwork=yes -p RuntimeMaxSec=130 -p MemoryMax=640M \
  "${reader[@]}" plan --engine "$bundle/llama-cli" --model "$bundle/qwen.gguf")
case "$1" in
  plan) printf '%s\n' "$plan"; exit ;;
  both) actions=(--allow hostname --allow resources) ;;
  *) actions=(--allow "$1") ;;
esac
printf '%s\n' "$plan" | "${common[@]}" -p RuntimeMaxSec=30 -p MemoryMax=64M \
  -p IPAddressDeny=any -p IPAddressAllow=localhost -p RestrictAddressFamilies=AF_INET \
  -p LoadCredential=agent:/opt/clusterpilot-releases/20261213-r1/agent.token \
  "${reader[@]}" read --node C "${actions[@]}"
