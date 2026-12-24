#!/usr/bin/env sh
# 猫爪远程信令健康检查（用于 systemd timer / cron / docker healthcheck 之外的手工或监控巡检）
# 用法：infra/scripts/healthcheck.sh [http://127.0.0.1:8080/healthz]
set -eu
URL="${1:-http://127.0.0.1:8080/healthz}"
BODY="$(curl -fsS --max-time 3 "$URL")"
case "$BODY" in
  *'"status":"ok"'*)
    printf '%s\n' "$BODY"
    ;;
  *)
    printf 'unhealthy: %s\n' "$BODY" >&2
    exit 1
    ;;
esac
