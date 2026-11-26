#!/bin/sh
# backend の開発 DB（mysql:8.0、コンテナ backend-db-1）からテスト用スキーマを作る。
# MariaDB で通らない照合順序（utf8mb4_0900_ai_ci）は utf8mb4_unicode_ci に置き換える。
set -eu
cd "$(dirname "$0")/.."
docker exec backend-db-1 sh -c 'mysqldump -uroot -p"$MYSQL_ROOT_PASSWORD" --no-data --skip-comments --skip-add-drop-table --no-tablespaces mofe_development 2>/dev/null' \
  | sed -e 's/utf8mb4_0900_ai_ci/utf8mb4_unicode_ci/g' -e 's/ AUTO_INCREMENT=[0-9]*//' \
  > tests/schema/schema.sql
echo "wrote tests/schema/schema.sql ($(grep -c 'CREATE TABLE' tests/schema/schema.sql) tables)"
