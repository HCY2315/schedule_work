#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
NS="${NS:-schedule}"
export KUBECONFIG="${K3S_KUBECONFIG:-$HOME/.kube/config}"
PUB="${PUB:-/home/chaoyue/workday-rs}"

command -v kubectl >/dev/null 2>&1 || { echo "未找到 kubectl"; exit 1; }

echo "==> 构建（musl 全静态）"
(cd rust && cargo build --release --target x86_64-unknown-linux-musl -p workday-server)

echo "==> 发布产物到 $PUB"
mkdir -p "$PUB"
install -m 0755 rust/target/x86_64-unknown-linux-musl/release/workday-server "$PUB/workday-server"
rm -rf "$PUB/static"
cp -R static "$PUB/static"

echo "==> 应用 Rust 版 Deployment（滚动升级，不停服）"
kubectl -n "$NS" apply -f deploy/k3s/app-rs.yaml
kubectl -n "$NS" rollout restart deploy/schedule-web
kubectl -n "$NS" rollout status deploy/schedule-web --timeout=180s

NODE_IP="$(kubectl get nodes -o jsonpath='{.items[0].status.addresses[?(@.type=="InternalIP")].address}' 2>/dev/null | grep -oE '([0-9]{1,3}\.){3}[0-9]{1,3}' | head -1)"
echo ""
echo "==> 完成（后端：Rust）"
echo "    访问: http://${NODE_IP:-<节点IP>}:30086"
echo "    本机: http://127.0.0.1:30086"
echo "    回滚: 切回旧版本代码后重跑本脚本（git checkout <ref> -- rust static）"
