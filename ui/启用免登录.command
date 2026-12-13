#!/bin/bash
# The owner starts this once on a private Mac. Hand off a single-use ticket in
# memory to the default browser. Do not write it to arguments, files or clipboard.
set -euo pipefail
state="$HOME/.clusterpilot-ui"
if [[ ! -s "$state/target" ]]; then
  printf '此 Mac 尚未配置 ClusterPilot 管理连接。请用已设置的通行密钥登录。\n' >&2
  exit 1
fi
target=$(cat "$state/target")
opts=(-o StrictHostKeyChecking=yes -o BatchMode=yes -o ConnectTimeout=12 -o ClearAllForwardings=yes -o ForwardAgent=no -T)
if [[ -f "$state/identity" ]]; then opts+=(-o IdentitiesOnly=yes -i "$(cat "$state/identity")"); fi
printf '正在为这台 Mac 的默认浏览器启用 30 天免登录…\n'
if ! ssh "${opts[@]}" "$target" '/opt/clusterpilot-web/clusterpilot-web handoff' |
  /usr/bin/osascript -l JavaScript -e '
    ObjC.import("AppKit");
    const input = $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
    const ticket = ObjC.unwrap($.NSString.alloc.initWithDataEncoding(input, $.NSUTF8StringEncoding)).trim();
    if (!/^[a-zA-Z0-9_-]{43}$/.test(ticket)) throw Error("无法确认管理连接。");
    const url = $.NSURL.URLWithString("https://cluster.aglearn.ai/access#connect=" + ticket);
    if (!$.NSWorkspace.sharedWorkspace.openURL(url)) throw Error("请检查默认浏览器。");
  ' >/dev/null; then
  printf '未能打开网页，请检查管理连接后重试。也可在网页选择其他登录方式。\n' >&2
  exit 1
fi
printf '请在默认浏览器中确认结果。以后可以直接打开 https://cluster.aglearn.ai/ 。\n'
