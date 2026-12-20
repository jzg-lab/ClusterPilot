#!/bin/bash
# This launcher only serves the disposable sample, never an existing workspace.
set -euo pipefail
cd "$(dirname "$0")/../.."
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

if [[ ! -d ui/node_modules/esbuild ]]; then
  echo '请先在项目根目录执行 npm ci --prefix ui 安装页面依赖。' >&2
  exit 1
fi
if command -v rustup >/dev/null && ! rustup show active-toolchain >/dev/null 2>&1; then
  if rustup toolchain list | grep -q '^1\.89\.0-'; then
    export RUSTUP_TOOLCHAIN=1.89.0
  fi
fi
node ui/cognition/build.mjs
cargo build --locked --manifest-path node-rs/Cargo.toml --example cognition_world
node-rs/target/debug/examples/cognition_world serve 0 |
while IFS= read -r line; do
  if [[ "$line" =~ ^http://127\.0\.0\.1:[0-9]+/$ ]]; then
    url="$line?view=atlas"
    printf '\n在本机查看双网与查询投影\n%s\n\n保持窗口打开，按 Control+C 结束并清理临时演示。\n' "$url"
    if [[ "${1:-}" != "--no-open" ]]; then
      open "$url" || echo '请用浏览器打开上面的地址。'
    fi
  fi
done
