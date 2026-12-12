#!/bin/bash
# 新しいジャッジサーバを足す。手元（この judge リポジトリ）で流すと、聞きながら次を順に行う。docs/go-judge/deploy.md の 1。
#
#   deploy/add-judge.sh <worker の ID> [VM の名前]        # 例: deploy/add-judge.sh judge-0
#
#   1. GCE の VM（judge0 か judge-0。無ければ judge0 を作る）と静的 IP。Spot なら起動し直す Cloud Scheduler のジョブも
#   2. 稼働中のほかの台から設定とシークレットを写す（手元のディスクには置かない）。イメージのタグと MOFE_WORKER_LEGACY_JUDGE は、
#      .env ではなく、その台で実際に動いているコンテナにそろえる
#   3. backend で、新しい VM の IP に 3306 を開け、DB のユーザーを作る
#   4. 新しい VM で deploy/setup.sh を流す（Docker、設定、pull、起動）
#   5. backend の judge_workers を見る
#
# 先に済ませておくこと: Healthchecks.io にチェックを作る（名前は ID、Period 1 分、Grace 3 分。ping の URL を聞く）。
# 作る、開ける、起動する前には必ず聞く。どの段階も今の状態を見て、足りないところだけを行う。
# 途中で止まったときも、手で途中まで進めてあるときも、同じコマンドを流せばよい。
# VM には gcloud compute ssh で入る（パスワードなしで sudo できる）。backend は GCE ではないので ssh。
# 環境変数: SEED_VM（写す元の VM。デフォルトは稼働中のほかの台）。ほかは deploy/gce/common.sh
# shellcheck disable=SC2029,SC2087 # ssh に渡すコマンドとヒアドキュメントの変数は、手元で展開する
set -euo pipefail

if [ $# -lt 1 ] || [ $# -gt 2 ] || ! [[ $1 =~ ^[a-z][a-z0-9-]{0,40}$ ]]; then
  echo "使い方: deploy/add-judge.sh <worker の ID> [VM の名前]   例: deploy/add-judge.sh judge-0" >&2
  exit 2
fi
id=$1
cd "$(dirname "$0")/.."
# shellcheck source=deploy/gce/common.sh
. deploy/gce/common.sh

names=("${id//-/}" "$id")
[ $# -lt 2 ] || names=("$2")
running=$(gc compute instances list --filter="name~^judge AND status=RUNNING" --format='value(name)') ||
  die "gcloud で VM の一覧を取得できません。${gcloud_bin} auth login が必要かもしれません。"
others=$(grep -vxF -e "${names[0]}" -e "${names[${#names[@]} - 1]}" <<<"$running" || true)
seed_vm=${SEED_VM:-$others}
if [ "$(grep -c . <<<"$seed_vm")" -gt 1 ]; then
  echo "稼働中の台: $(one_line "$others")"
  seed_vm=$(ask_value "設定のコピー元" "$(head -n 1 <<<"$others")")
fi
seed=
seed_ip=
seed_zone=
if [ -n "$seed_vm" ]; then
  read -r _ _ seed_zone _ seed_ip <<<"$(vm_info "$seed_vm")"
  [ -n "${seed_ip:-}" ] || die "コピー元の VM（${seed_vm}）の外部 IP を取得できません。"
  seed=vm:$seed_vm:$seed_zone
  echo "設定のコピー元: ${seed_vm}"
else
  echo "注意: 稼働中のほかの台がないため、設定のコピーと DB ユーザーの作成は行いません。"
fi

step "1. VM"
info=$(vm_info "${names[@]}")
[ "$(grep -c . <<<"$info")" -le 1 ] || die "候補の VM が複数あります。VM の名前を 2 つ目の引数で指定してください:
$info"
if [ -z "$info" ]; then
  vm=${names[0]}
  echo "VM ${vm} はまだありません。新規作成します（常時稼働なら Spot、コンテスト時だけならオンデマンド）。"
  machine=$(ask_value "マシンタイプ" t2d-standard-2)
  zone=$(ask_value "ゾーン" "${seed_zone:-asia-northeast1-b}")
  disk=$(ask_value "ディスク（GB、30 以上）" 30)
  spot=()
  model=オンデマンド
  if ask "Spot にしますか？"; then
    spot=(--provisioning-model=SPOT --instance-termination-action=STOP)
    model=Spot
  fi
  ask "${vm}（${machine}、${zone}、${disk} GB、${model}）と静的 IP ${vm}-ip を作成しますか？（課金が始まります）" || exit 1
  region=${zone%-*}
  gc compute addresses describe "$vm-ip" --region="$region" >/dev/null 2>&1 ||
    gc compute addresses create "$vm-ip" --region="$region"
  gc compute instances create "$vm" --zone="$zone" --machine-type="$machine" ${spot[@]+"${spot[@]}"} \
    --image-family=ubuntu-2604-lts-amd64 --image-project=ubuntu-os-cloud \
    --boot-disk-size="${disk}GB" --boot-disk-type=pd-balanced \
    --address="$vm-ip" --no-service-account --no-scopes \
    --metadata=mofe-worker-id="$id" --metadata-from-file=shutdown-script=deploy/gce/shutdown.sh
  info=$(vm_info "$vm")
fi
read -r vm status zone model new_ip <<<"$info"
# VM と worker の ID の対応はメタデータ mofe-worker-id に残す（remove-judge.sh が、VM が止まっていても確かめられるように）。
# 新しい VM は作るときに付ける。付いていない既存の VM は、VM の中の ID を確かめてから付ける（下の check_vm_id）
vm_id=$(vm_metadata "$vm" "$zone" mofe-worker-id) || die "${vm} のメタデータを読めません。"
if [ -n "$vm_id" ] && [ "$vm_id" != "$id" ]; then
  die "${vm} は worker ${vm_id} の VM です（メタデータ mofe-worker-id）。worker の ID と VM の名前を確認してください。"
fi
# check_vm_id: VM の .env と worker のコンテナの ID が ${id} と違えばやめる。どちらかがあって ${id} なら、
# メタデータが無ければ付ける。どちらも無ければ（setup.sh の前）付けずにおく
check_vm_id() {
  local remote
  remote=$(vm_worker_ids "$vm" "$zone") || die "${vm} の worker の ID を読めません（.env と docker を確認してください）。"
  remote=$(grep . <<<"$remote" | sort -u || true)
  [ -n "$remote" ] || return 0
  [ "$remote" = "$id" ] || die "${vm} は worker $(one_line "$remote")の台です（/opt/mofe-judge/.env か worker のコンテナ）。worker の ID と VM の名前を確認してください。"
  if [ -z "$vm_id" ]; then
    gc compute instances add-metadata "$vm" --zone="$zone" --metadata=mofe-worker-id="$id" >/dev/null
    vm_id=$id
    echo "${vm} にメタデータ mofe-worker-id=${id} を付けました。"
  fi
}
if [ "$status" = TERMINATED ]; then
  ask "${vm} は停止中です。起動しますか？" || exit 1
  gc compute instances start "$vm" --zone="$zone"
  read -r vm status zone model new_ip <<<"$(vm_info "$vm")"
fi
echo "${vm}: ${status}、${zone}、${model}、外部 IP ${new_ip:-なし}（worker の ID: ${id}）"
[ -n "$new_ip" ] || die "${vm} に外部 IP がありません。"

# DB のユーザーと ufw は IP で決まるので、止めても変わらない静的 IP にする
if [ -z "$(gc compute addresses list --filter="address=$new_ip" --format='value(name)')" ]; then
  ask "${new_ip} は一時的な IP で、VM を停止すると変わります。静的 IP（${vm}-ip）に変更しますか？" || exit 1
  gc compute addresses create "$vm-ip" --addresses="$new_ip" --region="${zone%-*}"
fi
if [[ $(vm_metadata "$vm" "$zone" shutdown-script) != *"stop -t 25 worker"* ]]; then
  if ask "停止時に worker を先に止める shutdown-script が未設定です。設定しますか？"; then
    gc compute instances add-metadata "$vm" --zone="$zone" --metadata-from-file=shutdown-script=deploy/gce/shutdown.sh
  fi
fi
# 写す元の台に startup-script があれば、中身を見せてから写す
if [ -n "$seed" ] && [ -z "$(vm_metadata "$vm" "$zone" startup-script)" ]; then
  vm_metadata "$seed_vm" "$seed_zone" startup-script >"$tmp/startup-script"
  if grep -q . "$tmp/startup-script"; then
    echo "${seed_vm} には次の startup-script（起動のたびに実行）が設定されています。"
    sed 's/^/  | /' "$tmp/startup-script"
    if ask "${vm} にも設定しますか？"; then
      gc compute instances add-metadata "$vm" --zone="$zone" --metadata-from-file=startup-script="$tmp/startup-script"
    fi
  fi
fi
if [ "$model" = SPOT ] && [ -z "$(keepalive_jobs "$vm")" ]; then
  if ask "Spot の回収後に VM を再起動するジョブ ${id}-keepalive（5 分ごと）を作成しますか？"; then
    starter=judge-starter@$project.iam.gserviceaccount.com
    gc compute instances add-iam-policy-binding "$vm" --zone="$zone" \
      --member="serviceAccount:$starter" --role=roles/compute.instanceAdmin.v1 >/dev/null
    gc scheduler jobs create http "$id-keepalive" --location="$scheduler_region" --schedule='*/5 * * * *' --http-method=POST \
      --uri="https://compute.googleapis.com/compute/v1/projects/$project/zones/$zone/instances/$vm/start" \
      --oauth-service-account-email="$starter" >/dev/null
  fi
fi

new=vm:$vm:$zone
# 作った直後や起動した直後は、つながるまで少しかかる
echo "${vm} への接続を確認中（gcloud compute ssh）"
connected=
for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do
  if on "$new" "sudo -n true" </dev/null; then
    connected=1
    break
  fi
  echo "接続できないため、10 秒後に再試行します。"
  sleep 10
done
[ -n "$connected" ] || die "${vm} に接続できないか、パスワードなしで sudo できません。次を確認してください:
  ${gcloud_bin} compute ssh ${vm} --zone=${zone} --project=${project} --command='sudo -n true'"
check_vm_id

prepare "$new"
COPYFILE_DISABLE=1 tar --no-xattrs -cf - deploy | on "$new" "tar -xf - -C $work"

step "2. 設定のコピー"
from=
if [ -n "$seed" ]; then
  # 動いているコンテナのイメージと MOFE_WORKER_LEGACY_JUDGE。.env は書き換えただけで反映していないことがある
  # shellcheck disable=SC2016 # 変数は VM で展開する
  running=$(on "$seed" 'f="--filter label=com.docker.compose.project=mofe-judge --filter label=com.docker.compose.service"
    sudo -n docker ps $f=worker --format "WORKER_TAG={{.Image}}" | sed "s/=.*:/=/"
    sudo -n docker ps $f=sandbox --format "SANDBOX_TAG={{.Image}}" | sed "s/=.*:/=/"
    sudo -n docker inspect $(sudo -n docker ps -q $f=worker) --format "{{range .Config.Env}}{{println .}}{{end}}" | grep ^MOFE_WORKER_LEGACY_JUDGE=' </dev/null) ||
    die "${seed_vm} で動いている worker を確認できません。"
  for k in WORKER_TAG SANDBOX_TAG MOFE_WORKER_LEGACY_JUDGE; do
    [ "$(grep -cE "^$k=[A-Za-z0-9._-]+$" <<<"$running")" = 1 ] || die "${seed_vm} で動いている ${k} が分かりません:
$running"
  done
  echo "${seed_vm} で動いているもの: $(one_line "$running")"
  in_file=$(on "$seed" "sudo -n grep -E '^(WORKER_TAG|SANDBOX_TAG|MOFE_WORKER_LEGACY_JUDGE)=' /opt/mofe-judge/.env" </dev/null)
  if [ "$(sort <<<"$in_file")" != "$(sort <<<"$running")" ]; then
    echo "注意: ${seed_vm} の /opt/mofe-judge/.env は、動いているものと違います: $(one_line "$in_file")"
    echo "      ${vm} には、動いているほうの値を使います。"
  fi
  on "$seed" "sudo -n tar -cf - -C /etc/mofe-judge worker.toml gcs.json db-ca.pem -C /opt/mofe-judge .env" </dev/null |
    on "$new" "cd $work && mkdir -m 700 seed && tar -xf - -C seed" || die "${seed_vm} の設定をコピーできません。"
  # タグと MOFE_WORKER_LEGACY_JUDGE は動いているほうの値にする。コア、shm、メモリ予算は台ごとの値なので写さない
  # （setup.sh が新しい台の CPU と MemTotal から決め、標準構成でなければ .env に書くよう求める）
  on "$new" "cd $work/seed && { grep -vE '^(WORKER_TAG|SANDBOX_TAG|MOFE_WORKER_LEGACY_JUDGE|SANDBOX_CPUSET|GOJUDGE_PARALLELISM|SANDBOX_SHM_SIZE|MOFE_SLOTS|SHADOW_SLOTS|MOFE_WORKER_MEMORY_BUDGET_GIB)=' .env; cat; } >compose.env" <<<"$running"
  from="--from $work/seed"
fi

step "3. backend の ufw と DB ユーザー"
if [ -n "$seed" ]; then
  echo "${backend} で次の 2 つを行います（設定済みのものは変わりません）。"
  echo "  - ufw で 3306 番を ${new_ip} に許可"
  echo "  - DB ユーザー 'mofe_worker'@'${new_ip}' の作成（パスワードは ${seed_vm} と同じ）"
fi
if [ -n "$seed" ] && ask "実行しますか？（${backend} の sudo）"; then
  hold=
  # worker は起動時に accepting を読んでから受け付ける（それより前のイメージは、最初の heartbeat までの 30 秒は取る）
  if ask "最初はジャッジを受け付けない状態（accepting = 0）にしますか？"; then
    hold="INSERT INTO mofe_production.judge_workers (id, hostname, image_tag, slots, accepting, started_at, heartbeat_at)
      VALUES ('$id', '', '', 0, 0, NOW(6), NOW(6)) ON DUPLICATE KEY UPDATE accepting = 0;"
  fi
  prepare "$backend"
  # パスワードは見ずに、写す元のユーザーのハッシュで作る（@h が NULL なら PREPARE で失敗する）
  on "$backend" "cat >$work/user.sql" <<SQL
SET @h = (SELECT HEX(authentication_string) FROM mysql.user
  WHERE User = 'mofe_worker' AND Host = '$seed_ip' AND plugin = 'caching_sha2_password');
SET @s = CONCAT('CREATE USER IF NOT EXISTS ''mofe_worker''@''$new_ip'' IDENTIFIED WITH caching_sha2_password AS 0x', @h, ' REQUIRE SSL');
PREPARE s FROM @s;
EXECUTE s;
GRANT 'mofe_worker_role' TO 'mofe_worker'@'$new_ip';
SET DEFAULT ROLE ALL TO 'mofe_worker'@'$new_ip';
$hold
SHOW GRANTS FOR 'mofe_worker'@'$new_ip' USING 'mofe_worker_role';
SQL
  on -t "$backend" "sudo ufw allow from $new_ip to any port 3306 proto tcp && sudo mysql <$work/user.sql"
fi

step "4. ${vm} のセットアップ"
on -t "$new" "sudo $work/deploy/setup.sh --id $id $from"
# setup.sh の後なら .env に ID がある（メタデータが無ければ、ここで付く）
check_vm_id
[ -n "$vm_id" ] || echo "注意: ${vm} の ID を確かめられなかったため、メタデータ mofe-worker-id を付けていません（remove-judge.sh は止まっている ${vm} を消せません）。"

step "5. judge_workers の確認（${backend} の sudo）"
echo "${id} の行で、image_tag がほかの台と同じ、bench_ms が近い、heartbeat_at が now_utc に近いことを確認してください。"
on -t "$backend" "sudo mysql mofe_production -e 'SELECT id, image_tag, slots, bench_ms, accepting, heartbeat_at, UTC_TIMESTAMP() AS now_utc FROM judge_workers'"
echo "accepting が 0 の場合は、確認後に backend の DB で次を実行するとジャッジを始めます。"
echo "  UPDATE judge_workers SET accepting = 1 WHERE id = '$id';"
