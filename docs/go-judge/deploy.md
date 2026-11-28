# ジャッジサーバの準備とデプロイ（S9b）

新しい worker（go-judge）を本番のサーバで動かす手順。切り替えの順番（段階 1〜4）は [cutover.md](cutover.md)。
本番の操作はすべてユーザーの確認を取ってから行う。

- 置くもの: `deploy/compose.yaml`（sandbox、worker、shadow）と `deploy/example/`（設定の例）
- イメージ: worker は `ghcr.io/mofecoder/mofe-judge-worker:sha-<7桁>`（`.github/workflows/worker.yml` の `image` job。feature/go-judge と main への push のたび）、sandbox は `ghcr.io/mofecoder/mofe-judge-sandbox:sha-<7桁>`（`images.yml`。今は `sha-d184f42`）

## 1. サーバ
- 要件はインフラ要件の Artifact（https://claude.ai/artifact/Wk9CUXGsXHbJXbALyYfnnW）。サーバの種類、台数、ネットワーク（DB と同じ内部ネットワークか）は別のチャットで決める。
- x86_64、cgroup v2 の Linux。Docker Engine と compose plugin（`docker compose version` が v2）。
- ディレクトリ:
  ```sh
  sudo mkdir -p /opt/mofe-judge /var/lib/mofe-judge/cache /var/lib/mofe-judge/shadow
  sudo install -d -m 700 -o root -g root /etc/mofe-judge
  ```
  - `/var/lib/mofe-judge/cache`: テストケースと checker のキャッシュ（worker が書き、sandbox は `/cache` として読み取り専用）。上限は `[cache] max_bytes`（既定 20 GiB）なので、ディスクは 30 GB 以上空けておく。
  - `/var/lib/mofe-judge/shadow`: shadow 比較の JSONL（段階 2）。
- `/opt/mofe-judge/compose.yaml` に `deploy/compose.yaml` を置き、隣に `.env`（`deploy/example/compose.env` を元にする。秘密は書かない）。

### CPU
- governor と SMT を確かめる（時間の揺れを減らす）:
  ```sh
  cat /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor | sort | uniq -c   # performance が望ましい
  cat /sys/devices/system/cpu/smt/active                                     # 1 なら SMT が有効
  lscpu -e=CPU,CORE,SOCKET,ONLINE                                            # 論理 CPU と物理コアの対応
  ```
  governor が powersave なら `cpupower frequency-set -g performance`（再起動で戻るので systemd の unit か tuned で固定する）。クラウドの VM では governor が無いことがある（そのままでよい）。
- **slot と `SANDBOX_CPUSET`**: worker は判定に「物理コアごとに1つ、コア 0 の物理コアは除く」を使う（`MOFE_SLOTS` が空のとき。`lscpu` の CORE が同じ論理 CPU は1つだけ使う）。worker 自身はコア 0（`cpuset: "0"`）。`SANDBOX_CPUSET` はコア 0 以外のすべて（例: 8 論理 CPU なら `1-7`）にして、slot のコアを必ず含める（含まないと go-judge が `failed to set cpuset limit` で Internal Error）。起動ログの `worker を起動した slots=[…]` で確かめる。
  - SMT が有効なら、slot に選ばれない兄弟の論理 CPU はコンパイルにも使わない（`compile_cores` は slot のコアだけを借りる）。
- **`GOJUDGE_PARALLELISM`**: go-judge が同時に動かすコマンドの数。slot 数と同じにする（slot は1件ずつ動かす。既定の「CPU 数」だと、コンテナから見える論理 CPU の数になる）。
- **`SANDBOX_SHM_SIZE`**: go-judge は fileId（コンパイルの成果物、提出の stdout。上限 64 MiB）を `/dev/shm/go-judge` に置く。目安は **slot 数 × 128 MiB ＋ 512 MiB**（stdout 64 MiB と成果物、checker の入出力の分。7 slot なら 1.4 GiB → `2g`）。足りないと `/run` が失敗して abandon（やり直し）が続く。

## 2. /etc/mofe-judge に置くファイル
すべて root、600。`deploy/example/` に例がある（値はダミー）。

| ファイル | 中身 | 読むもの |
|---|---|---|
| `worker.toml` | DB、GCS、出力、通知（`deploy/example/worker.toml`） | worker、shadow |
| `gcs.json` | GCS のサービスアカウント鍵（`[gcs] credentials`） | worker、shadow |
| `gojudge.env` | `ES_AUTH_TOKEN` と `MOFE_GOJUDGE_AUTH_TOKEN`（同じ値） | sandbox、worker、shadow |
| `shadow.env` | 読み取り専用の `MOFE_DB_URL`（下の SQL で作るユーザー） | shadow |

```sh
sudo install -m 600 worker.toml gcs.json shadow.env /etc/mofe-judge/
t=$(openssl rand -hex 32); printf 'ES_AUTH_TOKEN=%s\nMOFE_GOJUDGE_AUTH_TOKEN=%s\n' "$t" "$t" | sudo tee /etc/mofe-judge/gojudge.env >/dev/null; sudo chmod 600 /etc/mofe-judge/gojudge.env
```
- go-judge は `ES_AUTH_TOKEN` を読む（S9b に dev-sandbox で確かめた: `/run` と `/file` はトークンが無いか違うと 401、`/version` と `/config` はトークンなしでも 200）。worker は `Authorization: Bearer` を付ける。トークンが違うと worker は起動時（コンパイラの版を取る `/run`）に失敗する。
- `worker.toml` に書かないもの（compose.yaml が環境変数で渡す）: `MOFE_DB_WORKER_ID`、`MOFE_GOJUDGE_URL`、`MOFE_WORKER_LEGACY_JUDGE`、`MOFE_WORKER_IMAGE_TAG`、`MOFE_SLOTS`、`MOFE_GOJUDGE_AUTH_TOKEN`。
- `[gcs] credentials` はコンテナの中のパス（`/etc/mofe-judge/gcs.json`。ディレクトリごと読み取り専用でマウントする）。

## 3. ghcr からの pull
パッケージ（`mofe-judge-worker`、`mofe-judge-sandbox`）が非公開なら、`read:packages` だけの PAT（classic）でログインする:
```sh
echo "$PAT" | sudo docker login ghcr.io -u <GitHub のユーザー名> --password-stdin
```
公開にするなら GitHub の Packages の設定で変える（ログインは要らない）。

## 4. GCS: 出力のバケット（S7b）
```sh
REGION=$(gcloud storage buckets describe gs://cafecoder-testcase --format='value(location)')   # 既存と同じリージョン
gcloud storage buckets create gs://mofe-judge-output --location="$REGION" \
  --uniform-bucket-level-access --public-access-prevention
cat > /tmp/lifecycle.json <<'JSON'
{"rule":[{"action":{"type":"Delete"},"condition":{"age":3}}]}
JSON
gcloud storage buckets update gs://mofe-judge-output --lifecycle-file=/tmp/lifecycle.json
gcloud storage buckets add-iam-policy-binding gs://mofe-judge-output \
  --member=serviceAccount:<worker のサービスアカウント> --role=roles/storage.objectCreator
gcloud storage buckets add-iam-policy-binding gs://mofe-judge-output \
  --member=serviceAccount:<backend のサービスアカウント> --role=roles/storage.objectViewer
```
worker のサービスアカウントには、既存の source と testcase のバケットの読み取り（`roles/storage.objectViewer`）も要る。

## 5. 通知（S7c）
- **Discord**: 通知を送るチャンネルの「連携サービス → ウェブフック」で作り、URL を `[notify] discord_webhook` に書く。
- **Healthchecks.io**: サーバ1台につきチェックを1つ（名前は worker_id。`judge-1` など）。Period 1 分、Grace 3 分（worker は 30 秒ごとに ping する）。Integrations で Discord を有効にする。ping の URL を `[notify] healthcheck_url` に書く。
- デプロイや止めるときは、先にチェックを一時停止する（画面の Pause か `curl -X POST -H "X-Api-Key: $HC_API_KEY" https://healthchecks.io/api/v3/checks/<uuid>/pause`）。次の ping で自動的に再開する。

## 6. DB
### 本番の DB を確かめる（S9c）
```sql
SELECT VERSION();                         -- 10.0.19 のはず
SHOW VARIABLES LIKE '%ssl%';              -- have_ssl が YES か
SHOW CREATE TABLE submissions;            -- tests/schema/schema.sql と比べる
SHOW CREATE TABLE testcase_results;
SHOW CREATE TABLE judge_workers;          -- migration の後
```
- migration（S5 `20261126151036_add_judge_lease_to_submissions.rb`、`20261126151037_create_judge_workers.rb`、S7b `20261128120000_add_output_capture.rb`）は backend の feature/go-judge のデプロイで `bin/rails db:migrate` を流す（cutover.md の段階 1）。先に本番の DB のバックアップを取る。
- TLS: sqlx は `ssl-mode` が既定の PREFERRED だと、サーバが TLS に対応していれば必ず TLS にし、失敗しても平文に戻らない。rustls は TLS 1.2 以上だけ。worker の起動ログに DB のエラー（handshake など）が出たら、DB が同じホストか内部のネットワークにあることを確かめて、`[db] url` と `shadow.env` に `?ssl-mode=disabled` を付ける。

### worker のユーザー
worker は submissions（UPDATE）、testcase_results（INSERT）、judge_workers（INSERT / UPDATE）と、問題とテストケースの読み取りを使う。既存の旧ジャッジのユーザーを使ってもよい（`judge_workers` に INSERT できること）。

### 読み取り専用のユーザー（shadow 比較）
e2e（`tools/e2e.py shadow`）と同じ SQL。`<db>` は本番の DB 名、`<password>` は `openssl rand -hex 24` などで作る。MariaDB 10.0 には `CREATE USER IF NOT EXISTS` が無い。
```sql
CREATE USER 'mofe_shadow'@'%' IDENTIFIED BY '<password>';
GRANT SELECT ON `<db>`.`submissions` TO 'mofe_shadow'@'%';
GRANT SELECT ON `<db>`.`testcase_results` TO 'mofe_shadow'@'%';
GRANT SELECT ON `<db>`.`testcases` TO 'mofe_shadow'@'%';
GRANT SELECT ON `<db>`.`testcase_sets` TO 'mofe_shadow'@'%';
GRANT SELECT ON `<db>`.`testcase_testcase_sets` TO 'mofe_shadow'@'%';
GRANT SELECT ON `<db>`.`problems` TO 'mofe_shadow'@'%';
```
`'%'` はジャッジサーバのアドレスに絞ってよい。shadow 比較が終わったら `DROP USER 'mofe_shadow'@'%';`。

## 7. 旧ジャッジの入れ替え（legacy/coexist）
旧ジャッジのサーバで、今の手順（README の `cargo build --release`）と同じく `DATABASE_URL`（`.env`）のある環境でビルドする（sqlx 0.7.1 は `SQLX_OFFLINE` でビルドできない）。
```sh
git fetch origin && git checkout e45cc7b    # legacy/coexist
git submodule update --init                 # cafecoder-docker-rs（判定用イメージは変えないので作り直さない）
cargo build --release
# 判定中の提出が無いとき（CP / WIP が 0 件）に、今のプロセスを止めて新しいバイナリで起動する
./target/release/cafecoder-rs
```
- legacy/coexist は旧ジャッジの言語（`LANG_CMD` のキー。cutover.md の一覧）の提出だけを取り、CP / WIP / IE にするときに `updated_at` を書く（decisions.md の「新旧の並行運用」）。
- 戻すときは main のバイナリで起動し直す（段階 3 より前なら利用者から見て同じ）。

### MySQL 8.4 へのつなぎ方（段階 1。手順書の当日 11）
- `.env` の `DATABASE_URL` は `mysql://mofe_judge_old:...@<BACKEND_PRIV_IP>:3306/mofe_production`。`ssl-mode` は付けない。判定用コンテナに渡す `DOCKER_DATABASE_URL` を別に書いているなら、そちらも同じにする。
- 旧ジャッジと cafecoder-docker-rs の sqlx 0.7.1 は TLS の feature なしでビルドされているので、つなぎ方は平文だけ（`ssl-mode=required` は「SQLx was built without TLS support」で失敗する）。そのため、プライベートネットワークの中だけでつなぐ。
- 認証は `caching_sha2_password` のままでよい。キャッシュの無い完全認証も、平文のまま RSA で公開鍵を取ってつながる（mysql:8.4.13 で、`FLUSH PRIVILEGES` の後のビルドと実行で確かめた。S9c の A1）。つながらないときは、`mofe.cnf` に `mysql_native_password = ON` を足して再起動し、`mofe_judge_old` を `IDENTIFIED WITH mysql_native_password` で作り直す（これも A1 で通ることを確かめた。ログに非推奨の警告が出る）。
- **`init_connect` が要る**。cafecoder-docker-rs は checker が点数を出さないとき、`testcase_results.score`（bigint）に文字列 `'NULL'` を入れる。MariaDB 10.0（sql_mode が空）では警告だけで 0 が入るが、MySQL 8.4 の既定の `STRICT_TRANS_TABLES` ではエラー 1366 になり、判定が失敗する。手順書の `mofe.cnf` に次を書き、旧ジャッジのユーザーだけ sql_mode を空にする（root、Rails、worker には効かない）。
  ```ini
  init_connect = "SET SESSION sql_mode = IF(SUBSTRING_INDEX(CURRENT_USER(), '@', 1) = 'mofe_judge_old', '', @@SESSION.sql_mode)"
  ```
  つないだ後、旧ジャッジのユーザーで `SELECT CURRENT_USER(), @@SESSION.sql_mode;` の sql_mode が空であることを確かめる。
- 判定用のイメージは作り直さない。作り直すと、今の `rust:slim-bookworm` では cafecoder-docker-rs の依存（`time` 0.1 系）がビルドできない（rustc 1.79 ならビルドできる）。

## 8. 起動、更新、止める
```sh
cd /opt/mofe-judge
sudo docker compose pull
sudo docker compose up -d
sudo docker compose logs -f worker      # 「go-judge に接続した」「worker を起動した slots=[…]」「起動時ベンチマーク bench_ms=…」
```
- 確かめる: `SELECT * FROM judge_workers;`（`id` が `judge-1`、`image_tag` が `worker:sha-…+sandbox:sha-…`、`heartbeat_at` が 30 秒ごとに進む）、Healthchecks.io が up。
- **更新**: `.env` の `WORKER_TAG`（と `SANDBOX_TAG`）を変える → Healthchecks.io を一時停止 → `docker compose pull && docker compose up -d`。worker は SIGTERM で判定中の提出をやり直しに回してから止まる（`stop_grace_period: 60s`）。sandbox を入れ替えると fileId が消えるが、worker はやり直すので問題ない。
- **止める**: Healthchecks.io を一時停止 → `docker compose stop worker`（判定を受けないだけなら、DB で `UPDATE judge_workers SET accepting = 0 WHERE id = 'judge-1';`。heartbeat で読み、判定中の提出は最後まで行う）。
- ログは json-file（50 MB × 5）。`docker compose logs --since 1h worker`。
- `legacy_judge` を変える（段階 4）: `.env` の `MOFE_WORKER_LEGACY_JUDGE=false` → `docker compose up -d worker`。
