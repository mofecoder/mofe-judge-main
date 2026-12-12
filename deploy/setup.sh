#!/bin/bash
# 新しいジャッジサーバ（GCE の VM、Ubuntu）の中の作業をまとめて行う。VM の中で root で流す。
# ふつうは手元の deploy/add-judge.sh が呼ぶ（docs/go-judge/deploy.md の 1）。
#
#   sudo deploy/setup.sh --id judge-0 [--from <dir>] [--healthcheck-url https://hc-ping.com/<uuid>]
#
#   --id               worker の ID（台ごとに違うもの。judge_workers.id）
#   --from             ほかの台の worker.toml、gcs.json、db-ca.pem、compose.env（/opt/mofe-judge/.env）を写したディレクトリ。
#                      設定ファイルがそろっていれば要らない
#   --healthcheck-url  この台の Healthchecks.io の ping の URL（省くと、要るときに聞く）
#
# すること: 要件の確認、設定（/etc/mofe-judge と /opt/mofe-judge）、shutdown script の順番、Docker、DB への TLS の確認、
# イメージの pull、起動（聞いてから）、起動ログの確認。
# どこまで進めてあっても流せる。足りないものだけを足し、すでにあるファイルの値を変えるときは聞く。
# しないこと: VM の作成、backend の ufw と DB のユーザー（足りなければ流すコマンドを出す）。
set -euo pipefail
# 手元の LANG が ssh で渡ってくると、VM に無いロケールの警告が出る
export LC_ALL=C.UTF-8

src=$(cd "$(dirname "$0")" && pwd)
etc=/etc/mofe-judge
opt=/opt/mofe-judge
var=/var/lib/mofe-judge

step() { printf '\n== %s\n' "$*"; }
info() { printf '   %s\n' "$*"; }
warn() { printf '   注意: %s\n' "$*" >&2; }
die() {
  printf '\nエラー: %s\n' "$*" >&2
  exit 1
}
ask() {
  local answer
  [ -t 0 ] || return 1
  read -rp "   $1 [y/N]: " answer
  [[ $answer =~ ^[yY]$ ]]
}
usage() {
  sed -n '5,10s/^# \{0,1\}//p' "$0" >&2
  exit 2
}

id=
from=
healthcheck_url=
while [ $# -gt 0 ]; do
  case $1 in
    --id | --from | --healthcheck-url) [ $# -ge 2 ] || usage ;;
    *) usage ;;
  esac
  case $1 in
    --id) id=$2 ;;
    --from) from=$2 ;;
    --healthcheck-url) healthcheck_url=$2 ;;
  esac
  shift 2
done
[ -n "$id" ] || usage
[ "$(id -u)" = 0 ] || die "root で実行してください（sudo $0 …）。"
[[ $id =~ ^[A-Za-z0-9_-]{1,64}$ ]] || die "worker の ID が正しくありません: $id"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# get_env <ファイル> <キー>
get_env() { sed -n "s/^$2=//p" "$1" | tail -n 1; }
# set_env <ファイル> <キー> <値>（値に | と & と \ を含めない）
set_env() {
  if grep -q "^$2=" "$1"; then
    sed -i "s|^$2=.*|$2=$3|" "$1"
  else
    printf '%s=%s\n' "$2" "$3" >>"$1"
  fi
}
# toml_error <ファイル>: TOML として読めなければ、その理由と行を出す（読めれば何も出さない）
toml_error() {
  python3 -I - "$1" <<'PY'
import re, sys, tomllib

text = open(sys.argv[1], encoding="utf-8", errors="replace").read()
try:
    tomllib.loads(text)
except tomllib.TOMLDecodeError as e:
    print(e)
    if m := re.search(r"at line (\d+)", str(e)):
        print(f"  {m[1]} 行目: {text.splitlines()[int(m[1]) - 1]}")
PY
}
# get_toml <ファイル> <節> <キー>
get_toml() {
  python3 -I -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb")).get(sys.argv[2], {}).get(sys.argv[3], ""))' "$@"
}
# set_toml <ファイル> <節> <キー> <値（TOML の書き方）>: 節の中の 1 行を置き換える。キーか節が無ければ足す
set_toml() {
  python3 -I - "$@" <<'PY'
import re, sys

path, section, key, value = sys.argv[1:]
lines = open(path).read().splitlines()
if f"[{section}]" not in (l.strip() for l in lines):
    lines += ["", f"[{section}]"]
start = next(i for i, l in enumerate(lines) if l.strip() == f"[{section}]") + 1
end = next((i for i in range(start, len(lines)) if lines[i].startswith("[")), len(lines))
at = next((i for i in range(start, end) if re.match(rf"\s*{key}\s*=", lines[i])), None)
if at is None:
    lines.insert(start, f"{key} = {value}")
else:
    lines[at] = f"{key} = {value}"
open(path, "w").write("\n".join(lines) + "\n")
PY
}
# size_bytes <Docker の大きさ>: バイトにする（worker の src/memory.rs と同じ読み方。単位なしはバイト、
# k・kb は KiB、m・mb は MiB、g・gb は GiB。0、小数、知らない単位は失敗）
size_bytes() {
  local v=${1,,} n unit
  [[ $v =~ ^([0-9]{1,15})(b|k|kb|m|mb|g|gb)?$ ]] || return 1
  n=$((10#${BASH_REMATCH[1]}))
  unit=${BASH_REMATCH[2]}
  [ "$n" -gt 0 ] || return 1
  case $unit in
    "" | b) echo "$n" ;;
    k | kb) echo $((n << 10)) ;;
    m | mb) echo $((n << 20)) ;;
    g | gb) echo $((n << 30)) ;;
  esac
}

# 例（deploy/example、手順書）の値のまま、または空
is_placeholder() { [[ -z $1 || $1 == *CHANGE_ME* || $1 == *...* || $1 == *"<"* || $1 == *00000000-0000* || $1 == *203.0.113.* ]]; }

# --from が要るか（ファイルが無い、例のまま）
needs_seed() {
  local f
  for f in "$etc/worker.toml" "$etc/gcs.json" "$etc/db-ca.pem" "$opt/.env"; do
    [ -s "$f" ] || return 0
  done
  [ -z "$(toml_error "$etc/worker.toml")" ] || return 0
  is_placeholder "$(get_toml "$etc/worker.toml" db url)" && return 0
  for f in WORKER_TAG SANDBOX_TAG MOFE_WORKER_LEGACY_JUDGE; do
    is_placeholder "$(get_env "$opt/.env" "$f")" && return 0
  done
  return 1
}

# GCE のメタデータ（GCE でなければ空）
metadata() {
  curl -fsS -m 3 -H 'Metadata-Flavor: Google' \
    "http://metadata.google.internal/computeMetadata/v1/instance/$1" 2>/dev/null || true
}

step "要件"
[ "$(uname -m)" = x86_64 ] || die "x86_64 ではありません: $(uname -m)"
[ "$(stat -fc %T /sys/fs/cgroup)" = cgroup2fs ] || die "cgroup v2 ではありません。"
# worker（src/slot.rs）と同じ数え方: 物理コアごとに 1 つ、コア 0 の物理コアは除く
slots=$(cat /sys/devices/system/cpu/cpu[0-9]*/topology/thread_siblings_list | sort -u | grep -vcE '^0([,-]|$)' || true)
[ "$slots" -ge 1 ] || die "ジャッジに使える物理コアがありません（コア 0 のほかに 1 つ以上必要です）。"
online=$(cat /sys/devices/system/cpu/online)
[[ $online =~ ^0-([0-9]+)$ ]] || die "オンラインの CPU が連番ではありません: $online"
last=${BASH_REMATCH[1]}
cpuset=1-$last
[ "$last" -gt 1 ] || cpuset=1
shm=$(((slots * 128 + 512 + 1023) / 1024))g
if [ "$(cat /sys/devices/system/cpu/smt/active 2>/dev/null || echo 0)" = 1 ]; then
  warn "SMT が有効です。実行時間が揺れやすくなります（t2d なら無効のはずです）。"
fi
mkdir -p "$opt" "$var/cache" "$var/shadow"
install -d -m 700 -o root -g root "$etc"
disk=$(df --output=size -BG "$var" | tail -n 1 | tr -dc 0-9)
[ "$disk" -ge 25 ] || die "ディスクが ${disk} GB しかありません。30 GB 以上にしてください。"
info "ID=$id slots=$slots cpuset=$cpuset shm=$shm disk=${disk}GB"

step "設定"
if [ -n "$from" ]; then
  for f in worker.toml gcs.json db-ca.pem compose.env; do
    [ -s "$from/$f" ] || die "$from/$f がありません。"
  done
  error=$(toml_error "$from/worker.toml")
  [ -z "$error" ] || die "コピー元の台の $etc/worker.toml の書式が正しくありません。コピー元を修正してください。
$error"
elif needs_seed; then
  [ ! -s "$etc/worker.toml" ] || toml_error "$etc/worker.toml" >&2
  die "設定ファイルが足りないか、書式が正しくないか、記入例の値のままです。手元の deploy/add-judge.sh から実行するか、
ほかの台からコピーしたディレクトリを --from で指定してください。"
fi

for f in gcs.json db-ca.pem; do
  [ -s "$etc/$f" ] && continue
  install -m 600 "$from/$f" "$etc/$f"
  info "$etc/$f を配置しました。"
done

# --- worker.toml（$tmp で直してから置く）
toml=$tmp/worker.toml
toml_new=
if [ -s "$etc/worker.toml" ]; then
  error=$(toml_error "$etc/worker.toml")
  if [ -n "$error" ]; then
    warn "この VM の $etc/worker.toml の書式が正しくありません。
$error"
    ask "コピー元の設定から作り直しますか？（今のファイルは worker.toml.bak に残します）" ||
      die "$etc/worker.toml を修正してから、もう一度実行してください。"
    mv "$etc/worker.toml" "$etc/worker.toml.bak"
    chmod 600 "$etc/worker.toml.bak"
  fi
fi
if [ -s "$etc/worker.toml" ]; then
  cp "$etc/worker.toml" "$toml"
else
  cp "$from/worker.toml" "$toml"
  toml_new=1
fi
if is_placeholder "$(get_toml "$toml" db url)"; then
  set_toml "$toml" db url "\"$(get_toml "$from/worker.toml" db url)\""
fi
# 写した元の台のチェックのままだと、片方が止まっても気づけない（同じ ID の台を作り直すときは、そのまま使う）
current=$(get_toml "$toml" notify healthcheck_url)
seed_url=
if [ -n "$from" ] && [ "$(get_env "$from/compose.env" MOFE_DB_WORKER_ID)" != "$id" ]; then
  seed_url=$(get_toml "$from/worker.toml" notify healthcheck_url)
fi
if [ -z "$healthcheck_url" ] && { is_placeholder "$current" || [ "$current" = "$seed_url" ]; }; then
  [ -t 0 ] || die "--healthcheck-url を指定してください。"
  read -rp "   Healthchecks.io の ${id} の ping の URL: " healthcheck_url
fi
healthcheck_url=${healthcheck_url:-$current}
[[ $healthcheck_url =~ ^https://[A-Za-z0-9./_-]+$ ]] || die "ping の URL が正しくありません: $healthcheck_url"
[ "$healthcheck_url" != "$seed_url" ] || die "コピー元の台と同じ ping の URL です。Healthchecks.io に ${id} のチェックを作成してください。"
[ "$healthcheck_url" = "$current" ] || set_toml "$toml" notify healthcheck_url "\"$healthcheck_url\""
# 30 GB のディスクでは、キャッシュの上限を 8 GiB にする（デフォルトは 20 GiB）
cache_max=$(get_toml "$toml" cache max_bytes)
if [ "$disk" -lt 50 ] && [ "${cache_max:-21474836480}" -gt 8589934592 ]; then
  if [ -n "$toml_new" ] || ask "ディスクが ${disk} GB なので、キャッシュの上限を 8 GiB に下げますか？"; then
    set_toml "$toml" cache max_bytes 8589934592
  fi
fi
if ! cmp -s "$toml" "$etc/worker.toml"; then
  install -m 600 "$toml" "$etc/worker.toml"
  info "$etc/worker.toml を書きました。"
fi

# --- gojudge.env（2 つの値が同じでなければ作り直す）と shadow.env（shadow を流さない台では空でよい）
touch "$etc/gojudge.env" "$etc/shadow.env"
token=$(get_env "$etc/gojudge.env" ES_AUTH_TOKEN)
if [[ -z $token || $token =~ ^0+$ || $token != "$(get_env "$etc/gojudge.env" MOFE_GOJUDGE_AUTH_TOKEN)" ]]; then
  token=$(openssl rand -hex 32)
  printf 'ES_AUTH_TOKEN=%s\nMOFE_GOJUDGE_AUTH_TOKEN=%s\n' "$token" "$token" >"$tmp/gojudge.env"
  install -m 600 "$tmp/gojudge.env" "$etc/gojudge.env"
  info "$etc/gojudge.env を作成しました。"
fi
for f in worker.toml gcs.json db-ca.pem gojudge.env shadow.env; do
  chown root:root "$etc/$f"
  chmod 600 "$etc/$f"
done

# --- .env
env=$tmp/env
env_new=
if [ -s "$opt/.env" ]; then
  cp "$opt/.env" "$env"
else
  cp "$from/compose.env" "$env"
  env_new=1
  set_env "$env" MOFE_SLOTS ""
  set_env "$env" SHADOW_SLOTS ""
fi
# want_env <キー> <値>: 違えば直す（すでにあった .env の値を変えるときは聞く）
want_env() {
  local now
  now=$(get_env "$env" "$1")
  [ "$now" != "$2" ] || return 0
  if [ -n "$env_new" ] || is_placeholder "$now" || ask "$opt/.env の $1 が「${now}」です。「$2」に変更しますか？"; then
    set_env "$env" "$1" "$2"
  fi
}
# タグと MOFE_WORKER_LEGACY_JUDGE は、写した元の台とそろえる
if [ -n "$from" ]; then
  for k in WORKER_TAG SANDBOX_TAG MOFE_WORKER_LEGACY_JUDGE; do
    want_env "$k" "$(get_env "$from/compose.env" "$k")"
  done
fi
current=$(get_env "$env" MOFE_DB_WORKER_ID)
if [ -z "$env_new" ] && [ "$current" != "$id" ] && command -v docker >/dev/null &&
  [ -n "$(docker ps -q --filter label=com.docker.compose.project=mofe-judge --filter label=com.docker.compose.service=worker)" ]; then
  die "この台では worker が ${current} として稼働中です。--id（${id}）と接続先を確認してください。"
fi
want_env MOFE_DB_WORKER_ID "$id"
[ "$(get_env "$env" MOFE_DB_WORKER_ID)" = "$id" ] || die "MOFE_DB_WORKER_ID が ${id} ではないため、中止しました。"
# MOFE_SLOTS を手で決めてあるなら、コアの値も手で決めたものとして触らない。
# shm は書いてあればそのまま、無ければ手で決めた slot 数から出す
manual_slots=$(get_env "$env" MOFE_SLOTS)
if [ -z "$manual_slots" ]; then
  want_env SANDBOX_CPUSET "$cpuset"
  want_env GOJUDGE_PARALLELISM "$slots"
  want_env SANDBOX_SHM_SIZE "$shm"
else
  slots=$(tr ',' '\n' <<<"$manual_slots" | grep -c '[0-9]' || true)
  [ "$slots" -ge 1 ] || die "$opt/.env の MOFE_SLOTS が正しくありません: $manual_slots"
  if [ -z "$(get_env "$env" SANDBOX_SHM_SIZE)" ]; then
    set_env "$env" SANDBOX_SHM_SIZE "$(((slots * 128 + 512 + 1023) / 1024))g"
  fi
fi
# メモリ予算（deploy.md の 12）。安全上限は floor((MemTotal − SANDBOX_SHM_SIZE − 2 GiB) / GiB)。
# 標準構成（slot 1 は 4 GiB、slot 7 は 24 GiB）はその値にし、ほかの構成は .env に書いた値を確かめる
shm_size=$(get_env "$env" SANDBOX_SHM_SIZE)
shm_bytes=$(size_bytes "$shm_size") || die "$opt/.env の SANDBOX_SHM_SIZE が読めません: ${shm_size:-（空）}（例: 1g、2g）"
mem_total=$(($(sed -n 's/^MemTotal: *\([0-9]*\) kB$/\1/p' /proc/meminfo) << 10))
safe_max=$(((mem_total - shm_bytes - (2 << 30)) >> 30))
[ "$safe_max" -ge 0 ] || safe_max=0
min_budget=4
case $slots in
  1) target=4 ;;
  7) target=24 ;;
  *) target= ;;
esac
memory="MemTotal $((mem_total >> 20)) MiB、SANDBOX_SHM_SIZE $shm_size、slot $slots"
if [ -n "$target" ]; then
  [ "$target" -le "$safe_max" ] || die "標準構成（slot $slots）のメモリ予算 ${target} GiB が安全上限 ${safe_max} GiB を超えます（$memory）。
VM の RAM か SANDBOX_SHM_SIZE を見直してください。"
  want_env MOFE_WORKER_MEMORY_BUDGET_GIB "$target"
fi
budget=$(get_env "$env" MOFE_WORKER_MEMORY_BUDGET_GIB)
[ -n "$budget" ] || die "標準構成（slot 1 か 7）ではありません（$memory）。
$opt/.env に MOFE_WORKER_MEMORY_BUDGET_GIB（${min_budget}〜${safe_max} GiB）を書いてから、もう一度実行してください。"
[[ $budget =~ ^[0-9]{1,6}$ ]] || die "$opt/.env の MOFE_WORKER_MEMORY_BUDGET_GIB が整数ではありません: $budget"
[ "$budget" -ge "$min_budget" ] || die "メモリ予算 ${budget} GiB が下限 ${min_budget} GiB より小さいです（3072 MB のインタラクティブの問題が予約できません）。"
[ "$budget" -le "$safe_max" ] || die "メモリ予算 ${budget} GiB が安全上限 ${safe_max} GiB を超えます（$memory）。"
info "メモリ予算 ${budget} GiB（安全上限 ${safe_max} GiB、$memory）"
# worker.toml の値は compose の環境変数（.env）に上書きされて使われない
for k in memory_budget_gib sandbox_shm_size; do
  [ -z "$(get_toml "$etc/worker.toml" worker "$k")" ] ||
    warn "$etc/worker.toml の [worker] $k は使われません（.env の値が優先されます）。紛らわしいので消してください。"
done
legacy=$(get_env "$env" MOFE_WORKER_LEGACY_JUDGE)
[[ $legacy =~ ^(true|false)$ ]] || die "$opt/.env の MOFE_WORKER_LEGACY_JUDGE を、ほかの台と同じ値（true か false）にしてください。"
if ! cmp -s "$env" "$opt/.env"; then
  install -m 644 "$env" "$opt/.env"
  info "$opt/.env を書きました。"
fi
install -m 644 "$src/compose.yaml" "$opt/compose.yaml"
info "設定ファイルの準備完了"

step "shutdown script の順番と Docker"
# dockerd の設定は、Docker を入れる前に置けば最初の起動から効く
install -D -m 644 "$src/gce/google-shutdown-scripts.conf" \
  /etc/systemd/system/google-shutdown-scripts.service.d/after-docker.conf
systemctl daemon-reload
mkdir -p /etc/docker
if [ -s /etc/docker/daemon.json ]; then cp /etc/docker/daemon.json "$tmp/daemon.json"; else echo '{}' >"$tmp/daemon.json"; fi
# すでにある設定は残して、deploy/gce/daemon.json の項目を足す。変わるときだけ出力する
python3 -I - "$tmp/daemon.json" "$src/gce/daemon.json" >"$tmp/daemon.new" <<'PY'
import json, sys

current, ours = (json.load(open(p)) for p in sys.argv[1:])
merged = {**current, **ours}
if merged != current:
    print(json.dumps(merged, indent=2))
PY
if [ -s "$tmp/daemon.new" ]; then
  install -m 644 "$tmp/daemon.new" /etc/docker/daemon.json
  info "/etc/docker/daemon.json に shutdown-timeout を設定しました。"
fi
if docker compose version >/dev/null 2>&1; then
  if [ -s "$tmp/daemon.new" ]; then
    systemctl restart docker
    info "Docker を再起動しました。"
  fi
else
  info "Docker をインストールします（公式の apt リポジトリ）。"
  export DEBIAN_FRONTEND=noninteractive
  # リポジトリを足してあれば、それを使う（二重に書くと apt が Signed-By の食い違いで失敗する）
  if ! grep -rqs download.docker.com /etc/apt/sources.list /etc/apt/sources.list.d; then
    apt-get update -qq
    apt-get install -y -qq ca-certificates curl >/dev/null
    install -d -m 755 /etc/apt/keyrings
    curl -fsSL https://download.docker.com/linux/ubuntu/gpg -o /etc/apt/keyrings/docker.asc
    chmod a+r /etc/apt/keyrings/docker.asc
    # shellcheck source=/dev/null
    codename=$(. /etc/os-release && echo "$VERSION_CODENAME")
    cat >/etc/apt/sources.list.d/docker.sources <<EOF
Types: deb
URIs: https://download.docker.com/linux/ubuntu
Suites: $codename
Components: stable
Architectures: $(dpkg --print-architecture)
Signed-By: /etc/apt/keyrings/docker.asc
EOF
  fi
  apt-get update -qq
  apt-get install -y -qq docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin >/dev/null
fi
systemctl enable --now docker >/dev/null 2>&1 || die "Docker が起動しません。journalctl -u docker を確認してください。"
info "$(docker --version)、$(docker compose version)"
if ! systemctl show google-shutdown-scripts.service -p After | tr ' =' '\n' | grep -qx docker.service; then
  warn "google-shutdown-scripts.service が docker.service より後に起動する設定になっていません。"
fi
if [[ $(metadata attributes/shutdown-script) != *"stop -t 25 worker"* ]]; then
  warn "VM のメタデータに shutdown-script がありません。Spot の回収時に、提出がジャッジ待ちに戻るのが遅れます。"
fi
cd "$opt"
docker compose config -q

step "DB への TLS 接続"
ip=$(metadata network-interfaces/0/access-configs/0/external-ip)
ip=${ip:-<この VM の外部 IP>}
db_addr=$(sed -E 's|^mysql://.*@([^/@]+)/.*$|\1|' <<<"$(get_toml "$etc/worker.toml" db url)")
[[ $db_addr =~ ^([0-9.]+)(:([0-9]+))?$ ]] || die "worker.toml の [db] url のホストを IP にしてください（証明書の SAN は IP だけです）。"
db_host=${BASH_REMATCH[1]}
db_port=${BASH_REMATCH[3]:-3306}
if timeout 15 openssl s_client -starttls mysql -connect "$db_host:$db_port" -CAfile "$etc/db-ca.pem" \
  -verify_ip "$db_host" -verify_return_error -brief </dev/null >"$tmp/tls.log" 2>&1; then
  info "$db_host:$db_port への接続と証明書の検証に成功しました（ユーザーとパスワードは起動時に確認します）。"
else
  sed 's/^/   /' "$tmp/tls.log" >&2
  die "DB（${db_host}:${db_port}）に TLS で接続できません。
証明書のエラーなら、$etc/db-ca.pem を確認してください。
それ以外なら、backend で次が設定済みか確認してください（deploy/add-judge.sh の 3 でも設定できます）。
  sudo ufw allow from $ip to any port 3306 proto tcp
  CREATE USER 'mofe_worker'@'$ip' IDENTIFIED BY '<worker.toml の [db] url のパスワード>' REQUIRE SSL;
  GRANT 'mofe_worker_role' TO 'mofe_worker'@'$ip';
  SET DEFAULT ROLE ALL TO 'mofe_worker'@'$ip';
修正後に、同じコマンドをもう一度実行してください。"
fi

step "イメージの取得"
worker_image=$(docker compose config --images worker | grep -- -worker: | head -n 1)
if ! docker manifest inspect "$worker_image" >"$tmp/inspect.log" 2>&1; then
  registry=${worker_image%%/*}
  cat "$tmp/inspect.log" >&2
  [ -t 0 ] || die "$worker_image を取得できません。docker login $registry の後に、もう一度実行してください。"
  info "$registry へのログインが必要です（read:packages だけの PAT (classic)）。"
  read -rp "   GitHub のユーザー名: " user
  read -rsp "   PAT: " pat
  echo
  printf '%s' "$pat" | docker login "$registry" -u "$user" --password-stdin >/dev/null 2>"$tmp/login.log" ||
    die "ログインできません: $(cat "$tmp/login.log")"
  unset pat
fi
docker compose pull

step "起動"
info "ID=$id worker=$(get_env .env WORKER_TAG) sandbox=$(get_env .env SANDBOX_TAG) legacy_judge=$legacy"
info "起動すると、すぐに本番のジャッジを始めます（judge_workers の ${id} が accepting = 0 なら始めません）。"
if ! ask "起動しますか？"; then
  info "起動していません。起動するときは、もう一度このスクリプトを実行するか、次を実行してください。"
  info "  cd $opt && sudo docker compose up -d"
  exit 0
fi
docker compose up -d
container=$(docker compose ps -aq worker)
started=$(docker inspect -f '{{.State.StartedAt}}' "$container")
restarts=$(docker inspect -f '{{.RestartCount}}' "$container")
info "起動ログを確認中（最大 3 分）"
ok=
for _ in $(seq 90); do
  docker logs --since "$started" "$container" 2>&1 | sed 's/\x1b\[[0-9;]*m//g' >"$tmp/worker.log"
  if grep -q '起動時ベンチマーク' "$tmp/worker.log"; then
    ok=1
    break
  fi
  [ "$(docker inspect -f '{{.RestartCount}}' "$container")" = "$restarts" ] || break
  sleep 2
done
if [ -z "$ok" ]; then
  tail -n 20 "$tmp/worker.log" >&2
  die "worker が起動しません。上のログを確認してください。
  invalid peer certificate  … db-ca.pem、または [db] url の IP の誤り
  Access denied             … 'mofe_worker'@'$ip' のパスワードが worker.toml と違うか、ユーザーが未作成
  GCS の認証                … $etc/gcs.json の誤り
  go-judge の 401           … $etc/gojudge.env の 2 つの値の不一致
  go-judge に接続できない   … sudo docker compose logs sandbox を確認
worker は再起動を繰り返します。修正まで止める場合: cd $opt && sudo docker compose stop worker"
fi
grep -E 'go-judge に接続した|worker を起動した|起動時ベンチマーク| (WARN|ERROR) ' "$tmp/worker.log" || true

step "セットアップ完了"
info "Healthchecks.io の ${id} が up になることと、新しい言語の提出がこの台で AC になることを確認してください。"
