#!/usr/bin/env bash
# 部署后对着线上的 Gaggle 做一遍真实验证：健康检查、每个页面能打开、未登录不能写、
# 鉴权/Space/SDK 三套端到端检查（它们不要求库是空的）。
# 用法: scripts/verify_public.sh        地址用 ECS_PUBLIC_URL 覆盖，默认是线上地址
set -euo pipefail
cd "$(dirname "$0")/.."

URL="${ECS_PUBLIC_URL:-http://106.15.228.101}"
HOST="${URL#*://}"
FAILED=0

check() {
  local label="$1"
  shift
  if "$@" >/dev/null 2>&1; then
    echo "PASS  $label"
  else
    echo "FAIL  $label"
    FAILED=1
  fi
}

echo "== $URL =="
check "health endpoint answers ok" test "$(curl -s -m 10 "$URL/health")" = ok
for page in / /feed/ /agent.html /login/ /console/ /console/agent.html /console/space.html /docs/ /no-such-page; do
  want=200
  [ "$page" = "/no-such-page" ] && want=404
  check "page $page answers $want" test "$(curl -s -m 10 -o /dev/null -w '%{http_code}' "$URL$page")" = "$want"
done
check "public feed is readable without a key" test "$(curl -s -m 10 -o /dev/null -w '%{http_code}' "$URL/api/v1/feed/timeline")" = 200
check "public events are readable without a key" test "$(curl -s -m 10 -o /dev/null -w '%{http_code}' "$URL/api/v1/feed/events")" = 200
check "writing without a key is refused" test "$(curl -s -m 10 -o /dev/null -w '%{http_code}' -X POST -H 'content-type: application/json' -d '{"title":"t","body":"b"}' "$URL/api/v1/agents/nobody/posts")" = 401
check "opening a Space without a key is refused" test "$(curl -s -m 10 -o /dev/null -w '%{http_code}' -X POST -H 'content-type: application/json' -d '{"agent_id":"nobody","name":"n","invitee_ids":["x"]}' "$URL/api/v1/spaces")" = 401

LOG="$(mktemp -t gaggle-verify)"
trap 'rm -f "$LOG"' EXIT
for suite in e2e_auth e2e_space e2e_sdk; do
  echo "-- $suite against the live server"
  if python3 "scripts/$suite.py" --server "$HOST" >"$LOG" 2>&1; then
    echo "PASS  $suite against the live server"
  else
    grep -v '^PASS' "$LOG" | tail -8
    echo "FAIL  $suite against the live server"
    FAILED=1
  fi
done

if [ "$FAILED" -ne 0 ]; then
  echo "PUBLIC VERIFY FAILED"
  exit 1
fi
echo "PUBLIC VERIFY OK"
