#!/usr/bin/env bash
# 构建桌面安装包（deb + AppImage）
set -euo pipefail
cd "$(dirname "$0")/rust/crates/desktop"
echo "==> 生成图标"
cargo tauri icon icons/icon.png --output icons >/dev/null
echo "==> 构建安装包"
cargo tauri build --bundles deb,appimage
echo
echo "==> 产物："
ls -lh ../../target/release/bundle/deb/*.deb ../../target/release/bundle/appimage/*.AppImage
