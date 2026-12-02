#!/bin/sh
# テスト用のスキーマ tests/schema/schema.sql を作る。本番は MySQL 8.4（utf8mb4_0900_ai_ci）。
#
#   tools/dump-schema.sh               仮: backend の開発 DB（コンテナ backend-db-1）の --no-data の dump を
#                                      使い捨ての mysql:8.4 に入れ、手順書の当日 7 と同じ CONVERT TO を当ててから
#                                      もう一度 dump する（TEXT が MEDIUMTEXT になるなど、本番の形に寄せる）。view は入れない。
#   tools/dump-schema.sh --from FILE   本番の `mysqldump --no-data` を受け取り、AUTO_INCREMENT と DEFINER を除くだけ。
#
# どちらも AUTO_INCREMENT=N と DEFINER を除く。終わったら `cargo sqlx prepare -- --all-targets` を流す。
set -eu
cd "$(dirname "$0")/.."
out=tests/schema/schema.sql
# sed の正規表現のバッククォートと、コンテナの中で展開する $MYSQL_ROOT_PASSWORD は、わざと単一引用符に入れる。
# shellcheck disable=SC2016
strip() { sed -E -e 's/ AUTO_INCREMENT=[0-9]+//' -e 's/DEFINER=`[^`]+`@`[^`]+`//g'; }

if [ "${1:-}" = --from ]; then
  src=${2:?--from には本番の dump のファイルを渡す}
  { echo "-- 本番の mysqldump --no-data（$(basename "$src")）から tools/dump-schema.sh --from で作った。"; strip < "$src"; } > "$out"
  echo "wrote $out ($(grep -c 'CREATE TABLE' "$out") tables, --from $src)"
  exit 0
fi

name=mofe-dump-schema-$$
tmp=$(mktemp)
trap 'docker rm -f "$name" >/dev/null 2>&1 || true; rm -f "$tmp"' EXIT
dev() { docker exec backend-db-1 sh -c "$1"; }
# shellcheck disable=SC2016
dev 'mysqldump -uroot -p"$MYSQL_ROOT_PASSWORD" --no-data --skip-comments --skip-add-drop-table --no-tablespaces mofe_development 2>/dev/null' > "$tmp"
# shellcheck disable=SC2016
latest=$(dev 'mysql -uroot -p"$MYSQL_ROOT_PASSWORD" -N -e "SELECT MAX(version) FROM mofe_development.schema_migrations" 2>/dev/null')

docker run -d --name "$name" -e MYSQL_ROOT_PASSWORD=root -e MYSQL_DATABASE=mofe mysql:8.4 \
  --character-set-server=utf8mb4 --collation-server=utf8mb4_0900_ai_ci >/dev/null
my() { docker exec -i "$name" mysql -uroot -proot "$@" 2>/dev/null; }
i=0
until my -h127.0.0.1 -e 'SELECT 1' >/dev/null; do
  i=$((i + 1)); [ "$i" -lt 90 ] || { echo "mysql:8.4 が起動しない" >&2; exit 1; }
  sleep 1
done
my mofe < "$tmp"
# 手順書の当日 7 と同じ SQL
my -N mofe -e "SELECT CONCAT('ALTER TABLE \`', table_name, '\` CONVERT TO CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci;')
  FROM information_schema.tables WHERE table_schema = 'mofe' AND table_type = 'BASE TABLE';" | my mofe
ignore=$(my -N -e "SELECT CONCAT('--ignore-table=mofe.', table_name) FROM information_schema.views WHERE table_schema = 'mofe'")
# shellcheck disable=SC2086
{
  echo "-- 仮: backend の開発 DB（schema_migrations の最新 ${latest}）を mysql:8.4 で CONVERT TO してから tools/dump-schema.sh で作った。"
  echo "-- 本番の dump が取れたら tools/dump-schema.sh --from で差し替える。"
  docker exec "$name" mysqldump -uroot -proot --no-data --skip-comments --skip-add-drop-table --no-tablespaces $ignore mofe 2>/dev/null | strip
} > "$out"
echo "wrote $out ($(grep -c 'CREATE TABLE' "$out") tables, 開発 DB の migration ${latest})"
