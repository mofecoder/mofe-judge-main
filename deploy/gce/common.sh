# deploy/add-judge.sh と deploy/remove-judge.sh の共通部分（リポジトリのルートで読み込む）。
# 変数の直後に全角文字を書くときは ${x} にする（macOS の bash 3.2 は $x（ を変数名の続きとして読む）。
# shellcheck shell=bash
# shellcheck disable=SC2029 # ssh に渡すコマンドの変数は、手元で展開する
# 環境変数: BACKEND_HOST（backend の ssh の宛先）、GCP_PROJECT、GCLOUD（gcloud のパス）
# shellcheck disable=SC2034 # 読み込む側で使う
backend=${BACKEND_HOST:-cafecoder-back}
project=${GCP_PROJECT:-mofecoder}
# Cloud Scheduler のジョブを置くリージョン（VM のゾーンとは別でよい）
# shellcheck disable=SC2034
scheduler_region=asia-northeast1
# サーバのホームに作る作業用のディレクトリ（終わったら消す）
work=.mofe-add-judge

step() { printf '\n#### %s\n' "$*"; }
die() {
  printf '\nエラー: %s\n' "$*" >&2
  exit 1
}
ask() {
  local answer
  read -rp "$1 [y/N]: " answer
  [[ $answer =~ ^[yY]$ ]]
}
# ask_value <聞くこと> <デフォルト>
ask_value() {
  local answer
  read -rp "$1 [$2]: " answer
  echo "${answer:-$2}"
}

# one_line <複数行>: 空白でつないで 1 行にする
one_line() { tr '\n' ' ' <<<"$1"; }

gcloud_bin=${GCLOUD:-}
for p in gcloud "$HOME/google-cloud-sdk/bin/gcloud" "$HOME/Downloads/google-cloud-sdk/bin/gcloud"; do
  [ -n "$gcloud_bin" ] || gcloud_bin=$(command -v "$p" || true)
done
[ -n "$gcloud_bin" ] || die "gcloud が見つかりません。GCLOUD=<パス> で指定してください。"
gc() { "$gcloud_bin" --project="$project" "$@"; }

# on [-t] <サーバ> <コマンド>: サーバは vm:<VM の名前>:<ゾーン> か、ssh の宛先。-t は端末を付ける（聞くものを流すとき）
on() {
  local tty='' name zone
  if [ "$1" = -t ]; then
    tty=1
    shift
  fi
  if [[ $1 == vm:* ]]; then
    IFS=: read -r _ name zone <<<"$1"
    gc compute ssh "$name" --zone="$zone" --ssh-flag="-o ConnectTimeout=10" ${tty:+--ssh-flag=-t} --command="$2"
  else
    ssh ${tty:+-t} "$1" "$2"
  fi
}
tmp=$(mktemp -d)
# 使ったサーバだけを片付ける
used=()
cleanup() {
  local h
  rm -rf "$tmp"
  for h in ${used[@]+"${used[@]}"}; do
    on "$h" "rm -rf $work" </dev/null || echo "注意: ${h} の ~/${work} を削除できませんでした。手で削除してください（シークレットを含むことがあります）。" >&2
  done
}
trap cleanup EXIT
prepare() {
  used+=("$1")
  on "$1" "rm -rf $work && mkdir -m 700 $work" </dev/null
}

[ -t 0 ] || die "パスワードなどを入力するため、端末から実行してください。"

# vm_info <VM の名前>...: 名前、状態、ゾーン、SPOT か STANDARD、外部 IP（止まっていて静的 IP でなければ空）。無ければ何も出さない
vm_info() {
  gc compute instances list --filter="name=($*)" \
    --format='value[separator=" "](name,status,zone.basename(),scheduling.provisioningModel,networkInterfaces[0].accessConfigs[0].natIP)'
}
# vm_metadata <VM の名前> <ゾーン> <キー>
vm_metadata() {
  gc compute instances describe "$1" --zone="$2" --format="value(metadata.items.extract(\"$3\"))"
}
# vm_worker_ids <VM の名前> <ゾーン>: 動いている VM の /opt/mofe-judge/.env と worker のコンテナの MOFE_DB_WORKER_ID
# （1 行に 1 つ。重複はそのまま）。.env もコンテナも無ければ何も出さない。ssh、sudo、ファイル、docker のどれかを
# 読めなければ失敗する（「無い」と「読めない」を区別する）
vm_worker_ids() {
  on "vm:$1:$2" 'bash -euo pipefail -s' <<'SH'
sudo -n true
f=/opt/mofe-judge/.env
if sudo -n test -e "$f"; then
  sudo -n cat "$f" | sed -n 's/^MOFE_DB_WORKER_ID=//p'
fi
if command -v docker >/dev/null; then
  c=$(sudo -n docker ps -q --filter label=com.docker.compose.project=mofe-judge --filter label=com.docker.compose.service=worker)
  if [ -n "$c" ]; then
    # shellcheck disable=SC2086 # コンテナが複数あればすべて
    e=$(sudo -n docker inspect $c --format '{{range .Config.Env}}{{println .}}{{end}}')
    sed -n 's/^MOFE_DB_WORKER_ID=//p' <<<"$e"
  fi
fi
SH
}
# keepalive_jobs <VM の名前>: この VM を起動する Cloud Scheduler のジョブ
keepalive_jobs() {
  gc scheduler jobs list --location="$scheduler_region" --filter="httpTarget.uri~/instances/$1/start\$" --format='value(name.basename())'
}
