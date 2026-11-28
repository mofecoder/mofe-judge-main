#!/usr/bin/env bash
# e2e: MySQL 8.4、fake-gcs、go-judge、webhook（Discord と Healthchecks.io の代わり）、worker を compose で起動し、tests/e2e/cases.toml の提出を
# 判定させて、DB の最終状態を期待値と比べる。
#
#   SANDBOX=dev  tools/e2e.sh   # Mac など: dev-sandbox（images/dev-sandbox）をビルドして使う
#   SANDBOX=prod tools/e2e.sh   # x86_64: 本番の sandbox イメージ（SANDBOX_IMAGE で変えられる）
#
# SHADOW=1 で、verify の後に shadow 比較（自分自身との比較。S9b）も確かめる。
# STOP=1 で、判定中の worker を止めたとき（Spot の回収の再現。S9c）を確かめる。
# RESILIENCE=1 で、判定中に DB を再起動する・60 秒止めるときを確かめる（S9c）。
# KEEP=1 で終わった後もコンテナを残す（docker compose -f compose.e2e.yaml down -v で消す）。
set -euo pipefail
cd "$(dirname "$0")/.."

SANDBOX=${SANDBOX:-dev}
case "$SANDBOX" in
  dev)
    export SANDBOX_IMAGE=mofe-judge-dev-sandbox:local
    docker compose -f compose.dev.yaml build gojudge
    ;;
  prod)
    export SANDBOX_IMAGE=${SANDBOX_IMAGE:-ghcr.io/mofecoder/mofe-judge-sandbox:sha-d184f42}
    docker pull "$SANDBOX_IMAGE"
    ;;
  *) echo "SANDBOX は dev か prod" >&2; exit 2 ;;
esac
export SANDBOX E2E_GCS_PORT=${E2E_GCS_PORT:-4453} E2E_GOJUDGE_PORT=${E2E_GOJUDGE_PORT:-5051} E2E_WEBHOOK_PORT=${E2E_WEBHOOK_PORT:-4460}

compose() { docker compose -f compose.e2e.yaml "$@"; }
cleanup() {
  status=$?
  if [ "$status" != 0 ]; then
    echo "---- worker のログ（最後の 200 行）----"
    compose logs --no-color --tail 200 worker || true
  fi
  if [ "${KEEP:-0}" != 1 ]; then compose --profile worker down -v --remove-orphans >/dev/null 2>&1 || true; fi
  rm -f tests/e2e/.state.json tests/e2e/.shadow.jsonl
  exit "$status"
}
trap cleanup EXIT

compose --profile worker down -v --remove-orphans >/dev/null 2>&1 || true
compose build worker
tools/gen-test-certs.sh
compose up -d --wait mysql fake-gcs gojudge webhook
python3 tools/e2e.py seed
compose --profile worker up -d worker
python3 tools/e2e.py wait
python3 tools/e2e.py verify
if [ "${SHADOW:-0}" = 1 ]; then python3 tools/e2e.py shadow; fi
if [ "${STOP:-0}" = 1 ]; then python3 tools/e2e.py stop; fi
if [ "${RESILIENCE:-0}" = 1 ]; then python3 tools/e2e.py resilience; fi
