#!/bin/bash
# ジャッジサーバを外して消す。手元（この judge リポジトリ）で流す。docs/go-judge/deploy.md の 1。
#
#   deploy/remove-judge.sh <worker の ID> [VM の名前]        # 例: deploy/remove-judge.sh judge-1
#
#   0. VM が本当にこの worker の台かを、VM のメタデータ mofe-worker-id（add-judge.sh が付ける）と、動いていれば
#      /opt/mofe-judge/.env と worker のコンテナの MOFE_DB_WORKER_ID で確かめる。違うか確かめられなければやめる
#   1. backend で受け付けを止め（accepting = 0）、ジャッジ中のものが無くなるのを待つ。ほかに動いている台が無ければやめる
#   2. Cloud Scheduler のジョブと VM（ディスクも）を消す。VM の名前を打たないと消さない
#   3. backend で、judge_workers の行、DB のユーザー、ufw のルールを消す
#   4. 静的 IP を消す（3 で IP を使うので最後）
#
# 途中で止まったら、同じコマンドを流し直す（消したものは飛ばす）。環境変数は deploy/gce/common.sh。
# shellcheck disable=SC2087 # ヒアドキュメントの変数は、手元で展開する
set -euo pipefail

if [ $# -lt 1 ] || [ $# -gt 2 ] || ! [[ $1 =~ ^[a-z][a-z0-9-]{0,40}$ ]]; then
  echo "使い方: deploy/remove-judge.sh <worker の ID> [VM の名前]   例: deploy/remove-judge.sh judge-1" >&2
  exit 2
fi
id=$1
cd "$(dirname "$0")/.."
# shellcheck source=deploy/gce/common.sh
. deploy/gce/common.sh

names=("${id//-/}" "$id")
[ $# -lt 2 ] || names=("$2")
info=$(vm_info "${names[@]}") || die "gcloud で VM の一覧を取得できません。"
[ "$(grep -c . <<<"$info")" -le 1 ] || die "候補の VM が複数あります。VM の名前を 2 つ目の引数で指定してください:
$info"
vm=${names[0]}
status=
zone=
ip=
[ -z "$info" ] || read -r vm status zone _ ip <<<"$info"
if [ -n "$info" ]; then
  # 受け付けの停止は ${id}、VM と DB のユーザーの削除は ${vm} に対して行うので、両者が同じ台かを先に確かめる
  ids=$(vm_metadata "$vm" "$zone" mofe-worker-id)
  if [ "$status" = RUNNING ]; then
    # shellcheck disable=SC2016 # VM で展開する
    ids+=$'\n'$(on "vm:$vm:$zone" 'sudo -n sed -n "s/^MOFE_DB_WORKER_ID=//p" /opt/mofe-judge/.env
      c=$(sudo -n docker ps -q --filter label=com.docker.compose.project=mofe-judge --filter label=com.docker.compose.service=worker)
      [ -z "$c" ] || sudo -n docker inspect "$c" --format "{{range .Config.Env}}{{println .}}{{end}}" | sed -n "s/^MOFE_DB_WORKER_ID=//p"' </dev/null) ||
      die "${vm} の worker の ID を読めません（gcloud compute ssh と、パスワードなしの sudo を確認してください）。"
  fi
  ids=$(grep . <<<"$ids" | sort -u || true)
  if [ -z "$ids" ]; then
    die "${vm} が ${id} の VM か確かめられません（${status}、メタデータ mofe-worker-id なし）。起動してから流し直すか、
${vm} が ${id} の VM なら、次でメタデータを付けてから流し直してください:
  ${gcloud_bin} compute instances add-metadata ${vm} --zone=${zone} --project=${project} --metadata=mofe-worker-id=${id}"
  fi
  [ "$ids" = "$id" ] || die "${vm} は worker $(one_line "$ids")の VM で、${id} ではありません（メタデータ mofe-worker-id、.env、コンテナ）。何も変更していません。"
fi
# この VM の静的 IP（VM を消した後の流し直しでは、名前で探す）
address=$(gc compute addresses list --filter="name=$vm-ip" --format='value[separator=" "](name,region.basename(),address)')
[ -z "$ip" ] || address=$(gc compute addresses list --filter="address=$ip" --format='value[separator=" "](name,region.basename(),address)')
read -r address_name address_region address_ip <<<"$address"
ip=${ip:-$address_ip}
[ -n "$ip" ] || die "${id} の VM も静的 IP も見つかりません（消し終えているか、名前が違います）。"
jobs=$(keepalive_jobs "$vm")

echo "消す台: ${id}"
echo "  VM:          ${info:-なし（削除済み）}"
echo "  ジョブ:      ${jobs:-なし}"
echo "  静的 IP:     ${address:-なし}"
echo "  DB ユーザー: 'mofe_worker'@'${ip}'（shadow 比較の 'mofe_shadow'@'${ip}' もあれば）"
echo "先に Healthchecks.io の ${id} のチェックを一時停止してください（しないと通知が来ます）。"
ask "続けますか？（まだ何も消しません）" || exit 1
prepare "$backend"

if [ -n "$info" ]; then
  step "1. 受け付けの停止（${backend} の sudo）"
  # heartbeat_at は UTC（worker の接続の time_zone）。accepting は 30 秒ごとの heartbeat で読まれる
  on "$backend" "cat >$work/drain.sh" <<DRAIN
set -eu
q() { mysql -N mofe_production -e "\$1"; }
others=\$(q "SELECT COUNT(*) FROM judge_workers WHERE id <> '$id' AND accepting = 1 AND heartbeat_at > UTC_TIMESTAMP() - INTERVAL 2 MINUTE")
if [ "\$others" = 0 ]; then
  echo "${id} のほかに、稼働中で受け付けている台がありません。"
  exit 1
fi
q "UPDATE judge_workers SET accepting = 0 WHERE id = '$id'"
echo "受け付けを止めました。ジャッジ中のものが無くなるのを待ちます（最大 10 分）。"
sleep 40
for _ in \$(seq 56); do
  n=\$(q "SELECT (SELECT COUNT(*) FROM submissions WHERE judge_worker = '$id' AND judge_token IS NOT NULL)
    + (SELECT COUNT(*) FROM code_tests WHERE judge_worker = '$id' AND judge_token IS NOT NULL)")
  [ "\$n" != 0 ] || exit 0
  echo "ジャッジ中: \$n 件"
  sleep 10
done
echo "10 分待っても、ジャッジ中のものが残っています。"
exit 1
DRAIN
  on -t "$backend" "sudo bash $work/drain.sh" ||
    die "まだ何も消していません。${id} に受け付けを戻すには、backend の DB で: UPDATE judge_workers SET accepting = 1 WHERE id = '$id';"

  step "2. VM の削除"
  read -rp "VM ${vm} とディスクを消します。元に戻せません。消すなら VM の名前（${vm}）を入力してください: " answer
  [ "$answer" = "$vm" ] || die "何も消していません。${id} に受け付けを戻すには、backend の DB で: UPDATE judge_workers SET accepting = 1 WHERE id = '$id';"
  for job in $jobs; do
    gc scheduler jobs delete "$job" --location="$scheduler_region" --quiet
  done
  gc compute instances delete "$vm" --zone="$zone" --quiet
fi

step "3. backend の片付け（${backend} の sudo）"
on "$backend" "cat >$work/remove.sql" <<SQL
DROP USER IF EXISTS 'mofe_worker'@'$ip', 'mofe_shadow'@'$ip';
DELETE FROM mofe_production.judge_workers WHERE id = '$id';
SELECT id, image_tag, slots, accepting, heartbeat_at FROM mofe_production.judge_workers;
SQL
on -t "$backend" "sudo mysql <$work/remove.sql && sudo ufw delete allow from $ip to any port 3306 proto tcp"

step "4. 静的 IP の削除"
if [ -n "$address_name" ]; then
  gc compute addresses delete "$address_name" --region="$address_region" --quiet
fi
echo "完了しました。Healthchecks.io の ${id} のチェックも削除してください。"
