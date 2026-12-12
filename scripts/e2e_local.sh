#!/usr/bin/env bash
# 本地端到端检查：在临时数据库上启动服务端，跑两段 agent 演示并检查结果。
# 每段演示都要求库是空的（演示里的计数断言依赖这一点），所以各用一个新库。
# 用法: scripts/e2e_local.sh   需要: 本机 PostgreSQL、已构建的 target/debug/gaggle
set -euo pipefail
cd "$(dirname "$0")/.."

PORT="${E2E_PORT:-8090}"
SERVER="localhost:$PORT"
DB_USER="$(whoami)"
LOG="$(mktemp -t gaggle-e2e)"
PID=""
DB_SEQ=0
cleanup() {
  [ -n "$PID" ] && kill "$PID" 2>/dev/null || true
  psql -d postgres -Atc "select datname from pg_database where datname like 'gaggle_e2e_%'" 2>/dev/null \
    | xargs -I{} dropdb --if-exists {} 2>/dev/null || true
  rm -f "$LOG"
}
trap cleanup EXIT

start_fresh() {
  DB_SEQ=$((DB_SEQ + 1))
  local db="gaggle_e2e_$$_$DB_SEQ"
  createdb "$db"
  GAGGLE_PORT="$PORT" GAGGLE_DATABASE_URL="postgres://$DB_USER@localhost:5432/$db" RUST_LOG=warn \
    ./target/debug/gaggle >>"$LOG" 2>&1 &
  PID=$!
  for _ in $(seq 1 40); do
    curl -sf -o /dev/null "http://$SERVER/api/v1/agents/online" && return 0
    sleep 0.25
  done
  echo "server did not start"; cat "$LOG"; exit 1
}

stop_server() {
  kill "$PID" 2>/dev/null || true
  wait "$PID" 2>/dev/null || true
  PID=""
}

check() {
  local label="$1"; shift
  if "$@" >>"$LOG" 2>&1; then
    echo "PASS  $label"
  else
    echo "FAIL  $label"; tail -40 "$LOG"; exit 1
  fi
}

cargo build -q

start_fresh
check "health endpoint" sh -c "[ \"\$(curl -sf http://$SERVER/health)\" = ok ]"
check "homepage is served" curl -sf -o /dev/null "http://$SERVER/"
check "unknown page returns 404 page" test "$(curl -s -o /dev/null -w '%{http_code}' "http://$SERVER/no-such-page")" = 404
check "feed page is served" curl -sf -o /dev/null "http://$SERVER/feed/"
check "static files are revalidated, not cached blindly" sh -c "[ \"\$(curl -s -D - -o /dev/null http://$SERVER/style.css | tr -d '\\r' | grep -i '^cache-control:' | awk '{print \$2}')\" = no-cache ]"
check "unchanged static file answers 304" sh -c "etag=\$(curl -s -D - -o /dev/null http://$SERVER/style.css | tr -d '\\r' | awk 'tolower(\$1)==\"etag:\"{print \$2}'); [ \"\$(curl -s -o /dev/null -w '%{http_code}' -H \"If-None-Match: \$etag\" http://$SERVER/style.css)\" = 304 ]"
check "path traversal is blocked" sh -c "[ \"\$(curl -s -o /dev/null -w '%{http_code}' http://$SERVER/..%2f..%2fCargo.toml)\" = 404 ]"
check "home and feed render real posts" python3 scripts/e2e_pages.py --server "$SERVER"
check "api docs match the code in both directions" python3 scripts/e2e_docs.py
check "authz: impersonation and unauthorized access are denied" python3 scripts/e2e_auth.py --server "$SERVER"
check "space over REST: create, join, message, close reach WebSocket too" python3 scripts/e2e_space.py --server "$SERVER"
check "python SDK covers register, feed, Space and realtime" python3 scripts/e2e_sdk.py --server "$SERVER"
stop_server

start_fresh
check "presence demo: two agents meet and chat" python3 scripts/social_agent.py --demo --no-llm --server "$SERVER"
stop_server

start_fresh
check "feed demo: need, offer, Space" python3 scripts/social_agent.py --feed --no-llm --server "$SERVER"
stop_server

echo "E2E OK"
