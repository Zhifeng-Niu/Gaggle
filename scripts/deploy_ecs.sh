#!/usr/bin/env bash
# 把当前工作区的服务端和网页部署到 ECS（ssh 别名 ecs-fleet）。
# 服务端替换后做健康检查，失败则自动换回上一个二进制。网页目录整体交换，保留上一版。
# 用法: scripts/deploy_ecs.sh        需要: cargo-zigbuild、本机可 ssh ecs-fleet
set -euo pipefail
cd "$(dirname "$0")/.."

HOST="${ECS_HOST:-ecs-fleet}"
REMOTE_DIR=/opt/gaggle-social
PUBLIC_URL="${ECS_PUBLIC_URL:-http://106.15.228.101}"

echo "==> build (x86_64 linux, release)"
cargo zigbuild --release --target x86_64-unknown-linux-gnu -q

echo "==> upload"
ssh -o BatchMode=yes "$HOST" "rm -rf $REMOTE_DIR/frontend.new $REMOTE_DIR/stage && mkdir -p $REMOTE_DIR/frontend.new $REMOTE_DIR/stage"
scp -q -o BatchMode=yes target/x86_64-unknown-linux-gnu/release/gaggle "$HOST:$REMOTE_DIR/stage/gaggle"
tar -C frontend -cf - . | ssh -o BatchMode=yes "$HOST" "tar -C $REMOTE_DIR/frontend.new -xf -"

echo "==> switch and health-check"
ssh -o BatchMode=yes "$HOST" bash -s <<REMOTE
set -euo pipefail
cd $REMOTE_DIR
[ -f gaggle ] && cp gaggle stage/gaggle.prev
chmod 755 stage/gaggle
mv stage/gaggle gaggle
rm -rf frontend.prev
[ -d frontend ] && mv frontend frontend.prev
mv frontend.new frontend
systemctl restart gaggle

healthy() {
  for _ in \$(seq 1 30); do
    [ "\$(curl -sf -m 2 http://127.0.0.1:8080/health || true)" = ok ] && return 0
    sleep 1
  done
  return 1
}

if ! healthy; then
  echo "!! new server failed health check, rolling back"
  journalctl -u gaggle -n 30 --no-pager | tail -30
  if [ -f stage/gaggle.prev ]; then
    cp stage/gaggle.prev gaggle
    [ -d frontend.prev ] && { rm -rf frontend; mv frontend.prev frontend; }
    systemctl restart gaggle
    healthy && echo "rolled back to previous version" || echo "ROLLBACK ALSO UNHEALTHY — needs a human"
  fi
  exit 1
fi
rm -rf stage
echo "server active: \$(systemctl is-active gaggle)"
REMOTE

echo "==> public check"
code="$(curl -s -m 10 -o /dev/null -w '%{http_code}' "$PUBLIC_URL/health")"
[ "$code" = 200 ] || { echo "!! public health check returned $code"; exit 1; }
echo "deployed: $PUBLIC_URL"
