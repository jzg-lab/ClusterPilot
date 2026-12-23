#!/bin/bash
# Double-click to open only the synthetic owner workspace. No Linux grant.
set -euo pipefail
cd "$(dirname "$0")/../.."
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
umask 077
if [[ ! -d ui/node_modules/esbuild ]]; then
  echo '请先在项目根目录执行 npm ci --prefix ui 安装页面依赖。' >&2
  exit 1
fi
if command -v rustup >/dev/null && ! rustup show active-toolchain >/dev/null 2>&1; then
  for toolchain in 1.100.1 1.89.0; do
    if rustup toolchain list | grep -Fq "$toolchain-"; then
      export RUSTUP_TOOLCHAIN="$toolchain"
      break
    fi
  done
fi
export CARGO_TARGET_DIR="$PWD/node-rs/target"
echo '正在准备双空间样本。只在这台 Mac 上运行，不连接真实设备。'
node ui/cognition/build.mjs --service-lab
cargo build --locked --manifest-path node-rs/Cargo.toml --example service_spaces
echo '关闭此窗口结束体验。再次打开会建立全新样本。'
exec python3 -B scripts/service_spaces.py --open
