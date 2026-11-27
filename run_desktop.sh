#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
BIN="rust/target/release/workday-desktop"
if [ ! -x "$BIN" ]; then
  echo "==> 首次运行，编译桌面客户端（约 5 分钟）"
  (cd rust && cargo build --release -p workday-desktop)
fi
export WORKDAY_STATIC="${WORKDAY_STATIC:-$PWD/static}"
exec "$BIN" "$@"
