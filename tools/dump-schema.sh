#!/bin/sh
# backend の開発 DB（mysql:8.0、コンテナ backend-db-1）からテスト用スキーマを作る。
# 本番は MariaDB 10.0 なので、テスト DB（compose.test.yaml、compose.e2e.yaml の mariadb:10.0）で通るように直す。
# - MySQL 8.0 の照合順序（utf8mb4_0900_ai_ci）は MariaDB に無いので utf8mb4_unicode_ci に置き換える。
# - utf8mb4 のテーブルは ROW_FORMAT=DYNAMIC にする（10.0 の既定の COMPACT では index が 767 バイトまで）。
set -eu
cd "$(dirname "$0")/.."
docker exec backend-db-1 sh -c 'mysqldump -uroot -p"$MYSQL_ROOT_PASSWORD" --no-data --skip-comments --skip-add-drop-table --no-tablespaces mofe_development 2>/dev/null' \
  | sed -e 's/utf8mb4_0900_ai_ci/utf8mb4_unicode_ci/g' -e 's/ AUTO_INCREMENT=[0-9]*//' \
        -e 's/ENGINE=InnoDB DEFAULT CHARSET=utf8mb4/ENGINE=InnoDB ROW_FORMAT=DYNAMIC DEFAULT CHARSET=utf8mb4/' \
  > tests/schema/schema.sql
echo "wrote tests/schema/schema.sql ($(grep -c 'CREATE TABLE' tests/schema/schema.sql) tables)"
