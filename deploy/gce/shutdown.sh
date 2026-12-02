#!/bin/sh
# GCE の shutdown script（judge-1 と judge-2 のメタデータ shutdown-script。手順書の事前準備 6、deploy.md の 1）。
# Spot の回収（猶予は最大 30 秒）でも手での停止でも動く。worker に SIGTERM を送り、ジャッジ中の提出を
# ジャッジ待ちに戻して止まるのを 25 秒まで待つ（decisions.md の「止め方」）。
# - dockerd より先に動かすため、google-shutdown-scripts.service に After=docker.service を足す（google-shutdown-scripts.conf）。
# - compose の stop は「手で止めた」扱いになるので、worker は restart: always にしてある（VM が起動し直すと Docker が立ち上げる）。
docker compose -f /opt/mofe-judge/compose.yaml stop -t 25 worker
