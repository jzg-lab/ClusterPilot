#!/bin/bash
# Only the selected checkout gets a persistent, private workspace.
set -euo pipefail
umask 077
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
cd "$(dirname "$0")"
auto_open=yes
if [[ ${1:-} == --no-open ]]; then auto_open=no; shift; fi
case "$# ${1:-}" in
  "0 ") command=(./bin/clusterpilot serve 0);;
  "2 --local") command=(bash bin/serve_checkout.sh ./bin/clusterpilot "$2");;
  *) echo '用法　ClusterPilot.command [--no-open] [--local 绝对路径]' >&2; exit 2;;
esac

# Keep the session fragment out of terminal output and browser arguments.
tmp=$(mktemp -d "${TMPDIR:-/tmp}/clusterpilot.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
entry="$tmp/打开工作区.html"
"${command[@]}" | while IFS= read -r url; do
  [[ "$url" == http://127.0.0.1:* ]] || continue
  [[ "$url" =~ ^http://127\.0\.0\.1:([1-9][0-9]{0,4})/(#[a-f0-9]{32})?$ ]] && (( BASH_REMATCH[1] <= 65535 )) || exit 1
  if [[ $# == 0 ]]; then url+='?view=atlas'; fi
  printf '<!doctype html><meta charset="utf-8"><meta name="referrer" content="no-referrer"><meta http-equiv="refresh" content="0;url=%s">' "$url" > "$entry"
  echo 'ClusterPilot 已在本机启动。按 Control+C 退出。'
  if [[ "$auto_open" == no ]] || ! open "$entry"; then echo "$entry"; fi
  break
done
