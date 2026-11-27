#!/usr/bin/env bash
# 本地一键校验：单测 + 服务端构建 + 前端/脚本语法
set -euo pipefail
cd "$(dirname "$0")"
CARGO_BIN="${CARGO_BIN:-cargo}"
echo "==> 单元测试"
(cd rust && "$CARGO_BIN" test -p workday-core -p workday-server)
echo "==> 构建服务端（release）"
(cd rust && "$CARGO_BIN" build --release -p workday-server)
echo "==> 前端语法"
node --check static/app.js
echo "==> 脚本语法"
bash -n deploy_rust.sh package_desktop.sh run_desktop.sh
echo "CI OK"
