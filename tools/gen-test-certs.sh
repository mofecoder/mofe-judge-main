#!/bin/sh
# テスト用の DB の証明書を tests/tls/ に作る（S9c。gitignore 済み）。
# 手順書の「MySQL 8.4 を構築する」の openssl のコマンドをそのまま、本番と同じ Ubuntu（OpenSSL 3）のコンテナで流す。
#   ca.pem / ca-key.pem          自前の CA
#   server.pem / server-key.pem  DB のサーバ証明書。SAN は IP だけ（127.0.0.1 と compose.e2e.yaml の DB の固定 IP）
#   other-ca.pem                 検証に落ちることを確かめる用の、別の CA
# compose.test.yaml と compose.e2e.yaml の前に呼ぶ（tools/e2e.sh、.github/workflows/worker.yml）。
# すでにあれば何もしない（FORCE=1 で作り直す）。
set -eu
cd "$(dirname "$0")/.."
dir=tests/tls
if [ -f "$dir/server.pem" ] && [ "${FORCE:-0}" != 1 ]; then
  echo "tests/tls: すでにある（FORCE=1 で作り直す）"
  exit 0
fi
mkdir -p "$dir"
rm -f "$dir"/*.pem "$dir"/*.csr "$dir"/*.srl
docker run --rm -v "$PWD/$dir:/out" -w /out -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" -e DEBIAN_FRONTEND=noninteractive ubuntu:26.04 bash -euc '
apt-get update -qq >/dev/null && apt-get install -y -qq openssl >/dev/null
openssl version
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 \
  -keyout ca-key.pem -out ca.pem -subj "/CN=mofe-db-ca"
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
  -keyout server-key.pem -out server.csr -subj "/CN=mofe-db"
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca-key.pem -CAcreateserial -days 825 \
  -out server.pem -extfile <(printf "subjectAltName=IP:127.0.0.1,IP:172.30.99.10")
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 \
  -keyout other-ca-key.pem -out other-ca.pem -subj "/CN=mofe-db-ca"
rm -f server.csr ca.srl other-ca-key.pem
# mysqld（コンテナの中では uid 999）が鍵を読めるようにする。テスト用なので 644 でよい。
chmod 644 *.pem
chown "$HOST_UID:$HOST_GID" *.pem
openssl x509 -in server.pem -noout -ext subjectAltName
'
echo "tests/tls: 作った"
