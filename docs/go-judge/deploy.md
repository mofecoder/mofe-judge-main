# ジャッジサーバの準備とデプロイ（S9b、S9c）

新しい worker（go-judge）を本番のサーバ（GCE）で動かす手順。切り替えの順番（段階 1〜4）は [cutover.md](cutover.md)。
本番の操作はすべてユーザーの確認を取ってから行う。メンテナンス全体（DB の移行、Cloudflare、GCE の VM の作成）は手順書（https://claude.ai/artifact/775cuWr3dDaxve3VvLpmcy）を正とし、ここは judge リポジトリの側の詳しいことを書く。

- 置くもの: `deploy/compose.yaml`（sandbox、worker、shadow）と `deploy/example/`（設定の例）
- イメージ: worker は `ghcr.io/mofecoder/mofe-judge-worker:sha-<7桁>`（`.github/workflows/worker.yml` の `image` job。feature/go-judge と main への push のたび）、sandbox は `ghcr.io/mofecoder/mofe-judge-sandbox:sha-<7桁>`（`images.yml`。今は `sha-7aa3f05`。GCC 16.2.0 と 26 言語）

## 1. サーバ（GCE）
### 台を足す、外す（スクリプト）
新しい台は、手元の judge リポジトリで次を流すと、VM の作成から起動まで聞きながら進む（`deploy/add-judge.sh`。VM の中の作業は、それが呼ぶ `deploy/setup.sh`）。
```sh
deploy/add-judge.sh judge-0          # worker の ID。VM の名前は judge0 か judge-0（違う名前なら 2 つ目の引数）
```
- 先に Healthchecks.io にこの台のチェックを作り、ping の URL を用意する（5）。ほかに聞かれるのは、ghcr の PAT（3。`read:packages` だけ）と、backend の sudo のパスワード。
- VM には `gcloud compute ssh` で入る（パスワードなしで sudo できる）。backend には `ssh cafecoder-back`。
- `worker.toml`、`gcs.json`、`db-ca.pem`、`.env` は稼働中のほかの台から写す（複数あれば聞く。`SEED_VM` で決められる）。イメージのタグと `MOFE_WORKER_LEGACY_JUDGE` は、写す元の `.env` ではなく**実際に動いているコンテナ**にそろえ（食い違っていれば注意を出す）、ID、ping の URL、コアの値（`SANDBOX_CPUSET`、`GOJUDGE_PARALLELISM`、`SANDBOX_SHM_SIZE`）、30 GB のディスクのキャッシュの上限、go-judge のトークンはこの台のものにする。
- DB のユーザーは、写す元の台のユーザーのパスワードのハッシュを使って作る（パスワードは同じになる）。
- 今の状態を見て、足りないところだけを行う。途中で止まったときも、VM の作成などを手で済ませてあるときも、同じコマンドを流せばよい。すでにあるファイルの値を変えるときは聞く。止めていた台（judge-2）を起動した後に流すと、タグがほかの台とそろう（起動するとすぐジャッジを始めるので、先に `accepting = 0` にしておく。worker は起動時に accepting を読んでから受け付けるが、この修正より前のイメージは最初の heartbeat までの 30 秒は accepting = 0 でも提出を取る）。
- **外す**: `deploy/remove-judge.sh judge-1`。先に VM がその worker の台か（VM のメタデータ `mofe-worker-id`、動いていれば `.env` とコンテナの `MOFE_DB_WORKER_ID` も）を確かめ、違うか、読めないか、確かめられなければ何もしない。メタデータは add-judge.sh が付ける（新しい VM は作るとき、既存の VM は中の `.env` かコンテナの ID が一致したときだけ。どちらも無ければ setup.sh の後）。受け付けを止めてジャッジ中のものが無くなるのを待ち、Cloud Scheduler のジョブ、VM（ディスクも）、judge_workers の行、DB のユーザー、ufw のルール、静的 IP を消す。ほかに受け付けている台が無ければやめ、VM の名前を打つまで何も消さない。
- **入れ替える**（大きさを変えるなど）: 新しい台を足す → 提出で確かめて `accepting = 1` → 古い台を外す。
- 下は、スクリプトが行うことの詳しい説明（手で行うときの手順）。

### VM
- GCE の東京（asia-northeast1）の **t2d-standard-4**（4 vCPU = 物理コア 4、SMT なし）を 2 台（decisions.md の「インフラ」）。
  - `judge-1`: **Spot**（`--provisioning-model=SPOT --instance-termination-action=STOP`）。常時動かす。
  - `judge-2`: オンデマンド。ふだんは止めておき、コンテストのときだけ動かす（下の「judge-2 の運用」）。
- VM の作り方は手順書の事前準備 6（`gcloud compute instances create`。Ubuntu 26.04、ディスク 60 GB の pd-balanced、静的な外部 IP（`judge-1-ip`、`judge-2-ip`）、`--no-service-account --no-scopes`、`--metadata-from-file=shutdown-script=deploy/gce/shutdown.sh`）。
- 受信は SSH だけ（できれば IAP から）。DB（backend の MySQL）の ufw が 3306 をこの 2 つの IP に絞る。
- x86_64、cgroup v2（`stat -fc %T /sys/fs/cgroup` が `cgroup2fs`）。Docker Engine と compose plugin（`docker compose version` が v2）。

### 止まる順番（shutdown script、Spot の回収）
Spot の回収の猶予は最大 30 秒。shutdown script（`deploy/gce/shutdown.sh`）が `docker compose stop -t 25 worker` で worker に SIGTERM を送る。worker はジャッジ中の `/run` を待たずに提出をジャッジ待ちに戻して止まる（decisions.md の「止め方」。e2e の `STOP=1` で数秒）。そのために次の 2 つを置く（両方の VM）。
```sh
# shutdown script を dockerd より先に流す（After=docker.service。止めるときは逆順になる）
sudo install -D -m 644 deploy/gce/google-shutdown-scripts.conf \
  /etc/systemd/system/google-shutdown-scripts.service.d/after-docker.conf
# dockerd が先に止まる場合でも、コンテナを止めるのを 25 秒まで待つ（デフォルト 15 秒）。既にあれば中身を足す
sudo install -m 644 deploy/gce/daemon.json /etc/docker/daemon.json
sudo systemctl daemon-reload && sudo systemctl restart docker
systemctl show google-shutdown-scripts.service -p After | tr ' ' '\n' | grep docker   # docker.service が出る
sudo cat /etc/docker/daemon.json                                                       # "shutdown-timeout": 25
```
- worker は `restart: always`（deploy/compose.yaml）。shutdown script の `docker compose stop` は「手で止めた」扱いになり、`unless-stopped` だと VM が起動し直しても立ち上がらない。sandbox は dockerd が止めるので `unless-stopped` のままで戻る。
- 回収された judge-1 は、Cloud Scheduler の `judge-1-keepalive`（5 分ごとに `instances.start`）が起動し直す。ディスクは残るので、イメージとキャッシュもそのまま使える。意図して止めるときは、先に `gcloud scheduler jobs pause judge-1-keepalive --location=asia-northeast1`。
- 本番での確認は段階 2（cutover.md）: ジャッジ中に `gcloud compute instances stop judge-1 --zone=<ZONE>` → ジャッジ待ちに戻る → 5 分以内に起動し直してジャッジを続ける。

### judge-2 の運用（コンテストのとき）
- **始まる 30 分前**: `gcloud compute instances start judge-2 --zone=<ZONE>` → `UPDATE judge_workers SET accepting = 1 WHERE id = 'judge-2';`（止める前に 0 にしてある）→ `judge_workers` で `heartbeat_at` が進み、`bench_ms` が judge-1 に近いことを確かめる。Healthchecks.io のチェックは次の ping で自動的に再開する。
- **終わった後**: `UPDATE judge_workers SET accepting = 0 WHERE id = 'judge-2';`（heartbeat で読まれ、ジャッジ中の提出は最後まで行う）→ `SELECT (SELECT COUNT(*) FROM submissions WHERE judge_worker = 'judge-2' AND judge_token IS NOT NULL) + (SELECT COUNT(*) FROM code_tests WHERE judge_worker = 'judge-2' AND judge_token IS NOT NULL);` が 0 → Healthchecks.io の judge-2 のチェックを一時停止 → `gcloud compute instances stop judge-2 --zone=<ZONE>`。
- 止めたまま `.env` を変えたいときは、起動してから変えて `docker compose up -d worker`（段階 4 の `MOFE_WORKER_LEGACY_JUDGE=false` など）。

### その他
- ディレクトリ:
  ```sh
  sudo mkdir -p /opt/mofe-judge /var/lib/mofe-judge/cache /var/lib/mofe-judge/shadow
  sudo install -d -m 700 -o root -g root /etc/mofe-judge
  ```
  - `/var/lib/mofe-judge/cache`: テストケースと checker のキャッシュ（worker が書き、sandbox は `/cache` として読み取り専用）。上限は `[cache] max_bytes`（デフォルト 20 GiB）なので、ディスクは 30 GB 以上空けておく。
  - `/var/lib/mofe-judge/shadow`: shadow 比較の JSONL（段階 2）。
- `/opt/mofe-judge/compose.yaml` に `deploy/compose.yaml` を置き、隣に `.env`（`deploy/example/compose.env` を元にする。シークレットは書かない）。

### CPU
- governor と SMT を確かめる（時間の揺れを減らす）:
  ```sh
  cat /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor | sort | uniq -c   # performance が望ましい
  cat /sys/devices/system/cpu/smt/active                                     # 1 なら SMT が有効
  lscpu -e=CPU,CORE,SOCKET,ONLINE                                            # 論理 CPU と物理コアの対応
  ```
  governor が powersave なら `cpupower frequency-set -g performance`（再起動で戻るので systemd の unit か tuned で固定する）。クラウドの VM では governor が無いことがある（そのままでよい）。
- **t2d-standard-4 の値**（deploy/example/compose.env）: `SANDBOX_CPUSET=1-3`、`GOJUDGE_PARALLELISM=3`、`SANDBOX_SHM_SIZE=1g`（3 × 128 MiB ＋ 512 MiB）、`MOFE_SLOTS` は空（コア 1〜3 が選ばれる）。
- **slot と `SANDBOX_CPUSET`**: worker はジャッジに「物理コアごとに1つ、コア 0 の物理コアは除く」を使う（`MOFE_SLOTS` が空のとき。`lscpu` の CORE が同じ論理 CPU は1つだけ使う）。worker 自身はコア 0（`cpuset: "0"`）。`SANDBOX_CPUSET` はコア 0 以外のすべて（例: 8 論理 CPU なら `1-7`）にして、slot のコアを必ず含める（含まないと go-judge が `failed to set cpuset limit` で Internal Error）。起動ログの `worker を起動した slots=[…]` で確かめる。
  - SMT が有効なら、slot に選ばれない兄弟の論理 CPU はコンパイルにも使わない（`compile_cores` は slot のコアだけを借りる）。
- **`GOJUDGE_PARALLELISM`**: go-judge が同時に動かすコマンドの数。slot 数と同じにする（slot は1件ずつ動かす。デフォルトの「CPU 数」だと、コンテナから見える論理 CPU の数になる）。
- **`SANDBOX_SHM_SIZE`**: go-judge は fileId（コンパイルの成果物、提出の stdout。上限 64 MiB）を `/dev/shm/go-judge` に置く。目安は **slot 数 × 128 MiB ＋ 512 MiB**（stdout 64 MiB と成果物、checker の入出力の分。7 slot なら 1.4 GiB → `2g`）。足りないと `/run` が失敗して abandon（やり直し）が続く。

## 2. /etc/mofe-judge に置くファイル
すべて root、600。`deploy/example/` に例がある（値はダミー）。

| ファイル | 中身 | 読むもの |
|---|---|---|
| `worker.toml` | DB、GCS、出力、通知（`deploy/example/worker.toml`） | worker、shadow |
| `gcs.json` | GCS のサービスアカウントキー（`[gcs] credentials`） | worker、shadow |
| `gojudge.env` | `ES_AUTH_TOKEN` と `MOFE_GOJUDGE_AUTH_TOKEN`（同じ値） | sandbox、worker、shadow |
| `shadow.env` | 読み取り専用の `MOFE_DB_URL`（下の SQL で作るユーザー） | shadow |
| `db-ca.pem` | DB の証明書の CA（手順書の事前準備 3 の `ca.pem`） | worker、shadow |

```sh
sudo install -m 600 worker.toml gcs.json shadow.env db-ca.pem /etc/mofe-judge/
t=$(openssl rand -hex 32); printf 'ES_AUTH_TOKEN=%s\nMOFE_GOJUDGE_AUTH_TOKEN=%s\n' "$t" "$t" | sudo tee /etc/mofe-judge/gojudge.env >/dev/null; sudo chmod 600 /etc/mofe-judge/gojudge.env
```
- go-judge は `ES_AUTH_TOKEN` を読む（S9b に dev-sandbox で確かめた: `/run` と `/file` はトークンが無いか違うと 401、`/version` と `/config` はトークンなしでも 200）。worker は `Authorization: Bearer` を付ける。トークンが違うと worker は起動時（コンパイラのバージョンを取る `/run`）に失敗する。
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

## 6. DB（MySQL 8.4）
本番の DB は backend の VPS の MySQL 8.4（手順書で MariaDB 10.0.19 から移す）。worker と shadow は、インターネット越しに backend のグローバル IP へ、証明書を検証する TLS でつなぐ（decisions.md の「TLS」）。
```toml
# /etc/mofe-judge/worker.toml
[db]
url = "mysql://mofe_worker:<password>@<BACKEND_GLOBAL_IP>:3306/mofe_production?ssl-mode=verify_identity&ssl-ca=/etc/mofe-judge/db-ca.pem"
```
- ホストは IP で書く（証明書の SAN は IP だけ。名前では検証に落ちる）。`ssl-mode=disabled` は使わない。
- migration（S5 `20261126151036_add_judge_lease_to_submissions.rb`、`20261126151037_create_judge_workers.rb`、S7b `20261128120000_add_output_capture.rb`）は、手順書の当日 9（backend の feature/go-judge のデプロイで `bin/rails db:migrate`。cutover.md の段階 1）。
- つながらないとき: worker のログの DB のエラーを見る。`invalid peer certificate`（CA か IP が違う）、`Access denied … (using password: YES)`（パスワード、接続元の IP、REQUIRE SSL）、接続のタイムアウト（ufw、GCE の外向き）。

### worker と shadow のユーザー
手順書の当日 10 の SQL（`judge_workers` ができてから作る）。e2e（`tools/e2e.py` の `worker_grant_sql`、`shadow_grant_sql`）も同じ権限と REQUIRE SSL で作り、足りていることを確かめている（接続元だけ `'%'`）。
```sql
CREATE ROLE 'mofe_worker_role';
GRANT SELECT, UPDATE ON mofe_production.submissions TO 'mofe_worker_role';
GRANT SELECT, INSERT, DELETE ON mofe_production.testcase_results TO 'mofe_worker_role';
GRANT SELECT, INSERT, UPDATE ON mofe_production.judge_workers TO 'mofe_worker_role';
GRANT SELECT ON mofe_production.problems TO 'mofe_worker_role';
GRANT SELECT ON mofe_production.testcases TO 'mofe_worker_role';
GRANT SELECT ON mofe_production.testcase_sets TO 'mofe_worker_role';
GRANT SELECT ON mofe_production.testcase_testcase_sets TO 'mofe_worker_role';
GRANT SELECT ON mofe_production.contests TO 'mofe_worker_role';

CREATE USER 'mofe_worker'@'<JUDGE1_IP>' IDENTIFIED BY '...' REQUIRE SSL;
CREATE USER 'mofe_worker'@'<JUDGE2_IP>' IDENTIFIED BY '...' REQUIRE SSL;
GRANT 'mofe_worker_role' TO 'mofe_worker'@'<JUDGE1_IP>', 'mofe_worker'@'<JUDGE2_IP>';
SET DEFAULT ROLE ALL TO 'mofe_worker'@'<JUDGE1_IP>', 'mofe_worker'@'<JUDGE2_IP>';

-- shadow 比較用（比較が終わったら DROP USER する）
CREATE USER 'mofe_shadow'@'<JUDGE1_IP>' IDENTIFIED BY '...' REQUIRE SSL;
GRANT SELECT ON mofe_production.submissions TO 'mofe_shadow'@'<JUDGE1_IP>';
GRANT SELECT ON mofe_production.testcase_results TO 'mofe_shadow'@'<JUDGE1_IP>';
GRANT SELECT ON mofe_production.testcases TO 'mofe_shadow'@'<JUDGE1_IP>';
GRANT SELECT ON mofe_production.testcase_sets TO 'mofe_shadow'@'<JUDGE1_IP>';
GRANT SELECT ON mofe_production.testcase_testcase_sets TO 'mofe_shadow'@'<JUDGE1_IP>';
GRANT SELECT ON mofe_production.problems TO 'mofe_shadow'@'<JUDGE1_IP>';
```
shadow 比較が終わったら `DROP USER 'mofe_shadow'@'<JUDGE1_IP>';`。

### テスト用のスキーマを本番に合わせる
移行の後、本番で `mysqldump --no-data --skip-comments --skip-add-drop-table --no-tablespaces mofe_production > prod-schema.sql` を取り、手元で `tools/dump-schema.sh --from prod-schema.sql` → `cargo sqlx prepare -- --all-targets` → テスト（今の schema.sql は開発 DB から作った仮のもの。PROGRESS.md）。

## 7. 旧ジャッジの入れ替え（legacy/coexist）
旧ジャッジのサーバで、今の手順（legacy/coexist の README の `cargo build --release`）と同じく `DATABASE_URL`（`.env`）のある環境でビルドする（sqlx 0.7.1 は `SQLX_OFFLINE` でビルドできない）。
```sh
git fetch origin && git checkout e45cc7b    # legacy/coexist
git submodule update --init                 # cafecoder-docker-rs（ジャッジ用イメージは変えないので作り直さない）
cargo build --release
# ジャッジ中の提出が無いとき（CP / WIP が 0 件）に、今のプロセスを止めて新しいバイナリで起動する
./target/release/cafecoder-rs
```
- legacy/coexist は旧ジャッジの言語（`LANG_CMD` のキー。cutover.md の一覧）の提出だけを取り、CP / WIP / IE にするときに `updated_at` を書く（decisions.md の「新旧の並行運用」）。
- 戻すときは main のバイナリで起動し直す（段階 3 より前なら利用者から見て同じ）。

### MySQL 8.4 へのつなぎ方（段階 1。手順書の当日 11）
- `.env` の `DATABASE_URL` は `mysql://mofe_judge_old:...@<BACKEND_PRIV_IP>:3306/mofe_production`。`ssl-mode` は付けない。ジャッジ用コンテナに渡す `DOCKER_DATABASE_URL` を別に書いているなら、そちらも同じにする。
- 旧ジャッジと cafecoder-docker-rs の sqlx 0.7.1 は TLS の feature なしでビルドされているので、つなぎ方は平文だけ（`ssl-mode=required` は「SQLx was built without TLS support」で失敗する）。そのため、プライベートネットワークの中だけでつなぐ。
- 認証は `caching_sha2_password` のままでよい。キャッシュの無い完全認証も、平文のまま RSA で公開キーを取ってつながる（mysql:8.4.13 で、`FLUSH PRIVILEGES` の後のビルドと実行で確かめた。S9c の A1）。つながらないときは、`mofe.cnf` に `mysql_native_password = ON` を足して再起動し、`mofe_judge_old` を `IDENTIFIED WITH mysql_native_password` で作り直す（これも A1 で通ることを確かめた。ログに非推奨の警告が出る）。
- **`init_connect` が要る**。cafecoder-docker-rs は checker が点数を出さないとき、`testcase_results.score`（bigint）に文字列 `'NULL'` を入れる。MariaDB 10.0（sql_mode が空）では警告だけで 0 が入るが、MySQL 8.4 のデフォルトの `STRICT_TRANS_TABLES` ではエラー 1366 になり、ジャッジが失敗する。手順書の `mofe.cnf` に次を書き、旧ジャッジのユーザーだけ sql_mode を空にする（root、Rails、worker には効かない）。
  ```ini
  init_connect = "SET SESSION sql_mode = IF(SUBSTRING_INDEX(CURRENT_USER(), '@', 1) = 'mofe_judge_old', '', @@SESSION.sql_mode)"
  ```
  つないだ後、旧ジャッジのユーザーで `SELECT CURRENT_USER(), @@SESSION.sql_mode;` の sql_mode が空であることを確かめる。
- ジャッジ用のイメージは作り直さない。作り直すと、今の `rust:slim-bookworm` では cafecoder-docker-rs の依存（`time` 0.1 系）がビルドできない（rustc 1.79 ならビルドできる）。

## 8. 起動、更新、止める
```sh
cd /opt/mofe-judge
sudo docker compose pull
sudo docker compose up -d
sudo docker compose logs -f worker      # 「go-judge に接続した」「worker を起動した slots=[…]」「起動時ベンチマーク bench_ms=…」
```
- 確かめる: `SELECT * FROM judge_workers;`（`id` が `judge-1`、`image_tag` が `worker:sha-…+sandbox:sha-…`、`heartbeat_at` が 30 秒ごとに進む）、Healthchecks.io が up。
- **更新**: `.env` の `WORKER_TAG`（と `SANDBOX_TAG`）を変える → Healthchecks.io を一時停止 → `docker compose pull && docker compose up -d`。worker は SIGTERM で、ジャッジ中の `/run` を待たずに提出をやり直しに回して止まる（ふつうは数秒。`stop_grace_period: 60s`）。sandbox を入れ替えると fileId が消えるが、worker はやり直すので問題ない。
- **止める**: Healthchecks.io を一時停止 → `docker compose stop worker`。worker は `restart: always` なので、VM か Docker を起動し直すと立ち上がる（ずっと止めておくなら VM を止めるか、`accepting = 0` にする）（ジャッジを受けないだけなら、DB で `UPDATE judge_workers SET accepting = 0 WHERE id = 'judge-1';`。heartbeat で読み、ジャッジ中の提出は最後まで行う）。
- ログは json-file（50 MB × 5）。`docker compose logs --since 1h worker`。
- `legacy_judge` を変える（段階 4）: `.env` の `MOFE_WORKER_LEGACY_JUDGE=false` → `docker compose up -d worker`。

## 9. コードテスト（S10）のデプロイ
S9c（段階 1〜4 のどこかまで）の後に、ユーザーの確認を取って行う。順番を守る（古い worker は code_tests を見ないので、先に API を出すとコードテストが WJ のまま残る）。決めたことは decisions.md の「コードテスト」。
1. backend の migration（code_tests の列と index。backend の feature/go-judge のデプロイで `bin/rails db:migrate`）。
2. worker の DB の権限を足す（手順書の当日 10 の SQL は変えず、ここで足す。e2e の `WORKER_GRANTS` も同じ）:
   ```sql
   GRANT SELECT, UPDATE ON mofe_production.code_tests TO 'mofe_worker_role';
   ```
3. 新しい worker のイメージ（S10 の段階 B の後のタグ。PROGRESS.md）に入れ替える（8 の「更新」。judge-1 と judge-2 の両方）。
4. backend の API と frontend の画面を出す。コードテストが使えるのは `MOFE_JUDGE_LANGUAGES` が `both` / `new` のときだけ（`old` のあいだは新しい言語が active でない）。
5. 確かめる: 画面から Hello World（OK、exit_code 0）と無限ループ（TLE）が動く。worker のログに IE が無い。

## 10. インタラクティブ（S12）のデプロイ
ユーザーの確認を取って行う。順番を守る（**S12 の worker は `problems.judge_type` と `interactor_path` が無いと問題の SELECT で失敗する**ので、migration より先に入れ替えない。入れ替え前の worker は列を読まないので、migration だけ先に当てるのは構わない）。決めたことは decisions.md の「インタラクティブ」。worker の DB の権限は今のまま（problems の SELECT）。新しい台を足すときの手順は Claude Docs の「新しい worker（ジャッジサーバ）のセットアップ」（https://claude.ai/artifact/3uFQjDVDZC2kduprZ7vED4 ）。

1. **backend**（`ssh -t cafecoder-back`。`/srv/cafecoder-back`、systemd の `mofe-backend`。`.env.production` は root しか読めない）: feature/go-judge の 51c844d（migration は 033adeb の `20261202120000_add_interactive_to_problems.rb`）。
   ```sh
   cd /srv/cafecoder-back && git pull --ff-only origin feature/go-judge && git log --oneline -1   # 51c844d
   mkdir -p ~/tmp && TMPDIR=~/tmp bundle install -j3     # Gemfile は変わっていない
   # サービスと同じ環境で migration を流す（いつもの流し方があればそれでよい）
   sudo systemd-run --wait --pty --uid=cafecoder --working-directory=/srv/cafecoder-back \
     -p EnvironmentFile=/srv/cafecoder-back/.env.production -E RAILS_ENV=production -E HOME=/home/cafecoder \
     /home/cafecoder/.rbenv/shims/bundle exec rails db:migrate
   sudo systemctl restart mofe-backend && systemctl is-active mofe-backend
   sudo mysql mofe_production -e "SHOW COLUMNS FROM problems WHERE Field IN ('judge_type','interactor_path')"
   ```
   既存の問題は `judge_type = 'batch'` になる。backend はこの時点で、インタラクティブの問題への旧ジャッジの言語の提出とリジャッジを 422 にする。
2. **judge-1**（`ssh -t mofe-judge1`。今は `WORKER_TAG=sha-71998ce`）: Healthchecks.io の judge-1 を一時停止してから。
   ```sh
   cd /opt/mofe-judge
   sudo sed -i 's/^WORKER_TAG=.*/WORKER_TAG=sha-35ce0e2/' .env && grep WORKER_TAG .env
   sudo docker compose pull worker && sudo docker compose up -d worker
   sudo docker compose logs --since 3m worker | grep -E 'worker を起動した|bench_ms|ERROR'
   ```
3. **judge-2**: 止めてあるなら、次に起動したときに 2 と同じ入れ替えをする（起動した直後に古いイメージが列を読まずに動くのは構わない）。動いているなら今 2 と同じことをする。
4. **確かめる**（cafecoder-back）:
   ```sh
   sudo mysql mofe_production -e "SELECT id, image_tag, bench_ms, accepting, heartbeat_at FROM judge_workers"
   ```
   judge-1 の `image_tag` が `worker:sha-35ce0e2+sandbox:sha-d184f42`、`heartbeat_at` が進む、Healthchecks.io が up、worker のログに IE が無い。ふつうの提出（新しい言語）が AC になる。
5. **frontend**: 別のセッションの実装（`docs/go-judge/Claude outputs/interactive-frontend-prompt.md`）が終わってから出す。出すまでは問題の判定方式を画面から変えられないだけ（API では変えられる）。
6. **frontend を出した後に確かめる**: テスト用の問題を interactive にして interactor（例: `tests/e2e/interactors/guess.cpp`、テストケースは `tests/e2e/problems/guess/`）を上げ、AC（`tests/e2e/sources/guess_ac.cpp`）と TLE（`guess_noflush.cpp`）が期待どおりになる。旧ジャッジの言語で提出すると 422。

## 11. 言語のアップデートと追加のデプロイ
ユーザーの確認を取って行う。言語の定義（languages.toml）は worker のイメージに入っているので、**sandbox と worker は同じ変更のイメージにそろえて同時に入れ替える**（片方だけだと、worker の知らないパスや言語を sandbox が持たない）。backend は worker の後に出す（**backend を先に出すと、新しい言語の提出を古い worker が IE にする**）。手順は README の「言語をアップデートする」「言語を足す」でイメージを作ったあと。
1. **イメージ**: images.yml（sandbox のビルドと `smoke --all`）と worker.yml（`image`）が同じコミットで成功していること。sandbox は `sha-<images.yml のコミット>`、worker は `sha-<worker.yml のコミット>`。
2. **judge-1**（Healthchecks.io の judge-1 を一時停止してから）:
   ```sh
   cd /opt/mofe-judge
   sudo sed -i -e 's/^WORKER_TAG=.*/WORKER_TAG=sha-<worker>/' -e 's/^SANDBOX_TAG=.*/SANDBOX_TAG=sha-<sandbox>/' .env && grep _TAG .env
   sudo docker compose pull && sudo docker compose up -d     # sandbox を入れ替えると fileId が消えるが、worker はやり直す
   sudo docker compose logs --since 3m worker | grep -E 'worker を起動した|bench_ms|ERROR'
   ```
   sandbox のイメージは大きい（圧縮で 2 GB 前後）ので、pull が終わってから `up -d` する（pull の間は古いイメージのまま動く）。
3. **judge-2**: 動いていれば 2 と同じことをする。止めてあるなら、次に起動したときに入れ替える（それまでは accepting を 0 のままにする）。
4. **確かめる**: `SELECT id, image_tag, bench_ms, heartbeat_at FROM judge_workers` の `image_tag` が新しいタグ、bench_ms が今までと近い（GCC を上げたときは cpp23 のベンチマークの値が変わることがある）。
5. **backend**: judge の `languages.json` を `tools/sync-languages.sh` で同期したコミットを出す（`config/languages.json` を読むので、再起動が要る）。並行運用中（`MOFE_JUDGE_LANGUAGES=both`）でも新しい言語は【旧】の前に並ぶ。
6. **frontend**: 新しい言語の mime に合う CodeMirror のモードを足したコミットを出す（出す前は、その言語のエディタが色分けされないだけ）。
7. **確かめる**: 新しい言語でコードテスト（Hello World）と、適当な問題への提出（AC）。
- key はバージョンを含まないので、アップデートしても過去の提出は同じ key のまま新しい名前で表示される（リジャッジすると新しいバージョンでジャッジする）。
- 戻すときは `.env` の 2 つのタグを前の値に戻して `docker compose up -d`（足した言語の提出が残っていれば IE になる。backend も戻す）。

## 12. 問題ごとのメモリ上限のデプロイ
ユーザーの確認を取って行う。仕様は `docs/go-judge/memory-limit-judge.md`（Web 側は `memory-limit-web.md`）、決めたことは decisions.md の「問題ごとのメモリ上限とメモリ予算」。並行運用中（`MOFE_JUDGE_LANGUAGES=both`、Rust worker の `legacy_judge=true`）のまま、段階 4 を待たずに解禁する。旧ジャッジ（legacy/coexist）は 1024 MB 固定のまま動かす。

**対応する最初のイメージ**（初めて出したときに書く。**1024 以外の値の問題が残っている間は、これより前の worker のイメージを起動しない**。古い worker は列を読まずに 1024 MB でジャッジする。また、起動時に accepting を読む修正より前のイメージは、accepting = 0 でも最初の heartbeat までの 30 秒は提出を取るので、accepting = 0 だけでは止められない。増設のスクリプトと judge-2 の起動のときも同じ。出すのは accepting の修正も入った版にする）:

| | タグ | コミット |
|---|---|---|
| worker | `sha-<未記入>` | `<未記入>` |
| sandbox | 変更なし（今のタグのまま） | |

### 順番
1. **backend**: migration（`20261212000000_add_execution_memory_limit_to_problems.rb`。既存の問題は 1024）と受付の制御（解禁までは 1024 以外の保存をサーバで拒否し、画面でも変えられない）を全インスタンスに出す。**新しい worker は列が無いと問題の SELECT で失敗する**ので、worker より先に当てる（列があるだけなら古い worker はそのまま動く）。
2. **judge-0**（Healthchecks.io を一時停止してから）: 新しい compose.yaml（`SANDBOX_SHM_SIZE` と `MOFE_WORKER_MEMORY_BUDGET_GIB` が必須）、`.env` の予算、worker のタグを同時に変える（新しい worker は予算が無いと起動しない）。`deploy/setup.sh` を流し直してもよい（標準構成は予算を自動で書き、それ以外は書くよう求める）。手でするなら:
   ```sh
   cd /opt/mofe-judge
   grep MemTotal /proc/meminfo; grep -E '^(SANDBOX_SHM_SIZE|MOFE_SLOTS|GOJUDGE_PARALLELISM)=' .env
   # 安全上限 floor((MemTotal − SANDBOX_SHM_SIZE − 2 GiB) / GiB) 以下にする。judge-0（slot 1、shm 1g）は 4、judge-2（slot 7、shm 2g）は 24
   echo MOFE_WORKER_MEMORY_BUDGET_GIB=4 | sudo tee -a .env
   sudo install -m 644 <judge の deploy/compose.yaml を写したもの> compose.yaml
   sudo sed -i 's/^WORKER_TAG=.*/WORKER_TAG=sha-<worker>/' .env && grep -E '_TAG|BUDGET|SHM' .env
   sudo docker compose config -q && sudo docker compose pull worker && sudo docker compose up -d
   sudo docker compose logs --since 3m worker | grep -E 'メモリ予算|worker を起動した|bench_ms|WARN|ERROR'
   ```
   ログの「メモリ予算」に MemTotal、shm、予算、安全上限、`default_parallelism`（既定の問題を同時にジャッジできる数。slot 数と同じになること）が出る。予算が安全上限を超える、下限 4 より小さい、shm が読めないときは理由を出して起動しない。
3. **judge-2**: **解禁（6）より前に**入れ替える。動いているなら 2 と同じこと（予算 24）。止めてあるなら accepting を 0 にしてから起動し、2 と同じことをしてから accepting を 1 にする（今の judge-2 のイメージは起動時に accepting を読まないので、起動直後の 30 秒は提出を取りうる。解禁前はすべての問題が 1024 MB なので、取っても誤判定にはならない）。解禁前に入れ替えられなければ、入れ替えるまで judge-2 を起動しない（accepting = 0 だけに頼らない）。
4. **ヒープの実測**（下の「ヒープの実測」）を judge-0 と judge-2 で行い、下の表に書く。
5. **確かめる**: `SELECT id, image_tag, accepting, heartbeat_at FROM judge_workers` で受け付ける全台が新しいタグ。ふつうの提出が AC、worker のログに IE が無い。
6. **Web で解禁**（backend の設定と frontend。memory-limit-web.md）。並行運用中は 1024 MB 以外の問題で旧言語の新規提出とリジャッジを backend が 422 にする（一括のリジャッジは 1 件でもあれば全件を拒否する）。
7. **解禁の後に確かめる**: テスト用の問題を 512 MB にして、Java の提出で `Runtime.getRuntime().maxMemory()` が 512 MiB 前後になる（smoke の `tests/smoke/java/heap.java` に stdin で `536870912` を渡すと `OK <バイト数>`）。3072 MB のインタラクティブの問題でも IE にならず、ログの `memory_wait_ms` と `permits=32` が出る。

### 運用の注意
- **worker と shadow の予算は共有されない**: 同じホストで `docker compose run --rm shadow …` を worker と同時に流すと、それぞれが自分の予算で予約する。同時に流すなら、両方の予算の合計が安全上限に入るよう shadow の予算を下げる（`-e MOFE_WORKER_MEMORY_BUDGET_GIB=…`。下限は 4）か、accepting を 0 にしてから流す。
- **予約待ち**: 予約は問題を読んだ後、コンパイルの前に一括で行う。待っている間は WJ / WR のまま、lease は延ばし続ける。待っている間も slot のコアと evict の読み取りロックを持つので、キャッシュの強制 evict（600 秒ごと）の書き込み待ちが、ほかの slot の次の受付を遅らせることがある。確保のときに judge_attempts が増えるので、待っている間に worker を止めても試行を 1 回使う（上限を超えると IE で知らせる）。
- **予算が足りないときの見え方**: 既定の問題（16 permit）なら予算 4 GiB で 2 件、24 GiB で 12 件まで同時に動く。3072 MB のインタラクティブ（32 permit）は予算 4 GiB の台では 1 件ずつになり、ほかの slot は待つ。ログの `memory_wait_ms` が長く続くなら予算か台の大きさを見直す。
- **ロールバック**: 問題のメモリ上限の設定変更を止め、旧言語の受付の制御は残す。戻す台の `judge_workers.accepting` を 0 にし、heartbeat で読まれ、処理中のジョブ（`SELECT (SELECT COUNT(*) FROM submissions WHERE judge_worker = '<ID>' AND judge_token IS NOT NULL) + (SELECT COUNT(*) FROM code_tests WHERE judge_worker = '<ID>' AND judge_token IS NOT NULL)`）が 0 になってから止める。起動してよいのは上の表の版以降だけで、タグと `.env` を確かめてから accepting を 1 に戻す。対応する版が無ければ止めたままにする。問題の値の一律の書き換えや結果の削除はしない。

### ヒープの実測
変更の前後で、同じ sandbox に 512・1024・3072 MB の `RunLimits` を与え、`request::run` が作るリクエストで動かした**提出プログラム自身の出力**を記録する（smoke の heap ケース。`tests/smoke/<key>/heap.<ext>` が stdin のメモリ上限のバイト数に対して実効ヒープを測り、範囲内なら `OK <バイト数>`、外なら `NG <バイト数>` を出し、smoke は判定と実測値（バイト数、MiB、上限に対する割合）を備考に出す）。Java・Kotlin は `Runtime.getRuntime().maxMemory()`（上限の 85〜100%）、JavaScript・TypeScript は `v8.getHeapStatistics().heap_size_limit`（上限〜上限 + 256 MiB）、C# は `GC.GetGCMemoryInfo().TotalAvailableMemoryBytes`（90〜100%）。範囲は images.yml の Summary の実測値を見て詰める。images.yml の `smoke --all` は push のたびにこれを流す（x86_64、GitHub の runner）。
```sh
# 手元（judge のリポジトリ）から VM に smoke のケースと変更前の languages.toml を送る
git show <変更前のコミット>:languages.toml > /tmp/languages.before.toml
COPYFILE_DISABLE=1 tar -cf - tests/smoke -C /tmp languages.before.toml |
  gcloud compute ssh <VM> --zone=<ZONE> --command='rm -rf ~/heap && mkdir ~/heap && tar -xf - -C ~/heap'
# VM で（新しい worker のイメージ。ジャッジと重なると時間が揺れるので accepting を 0 にしてから）
cd /opt/mofe-judge
for toml in /usr/local/share/mofe-judge/languages.toml /heap/languages.before.toml; do
  sudo docker compose run --rm --no-deps -v "$HOME/heap:/heap:ro" --entrypoint mofe-judge-worker worker \
    smoke --gojudge http://sandbox:5050 --languages "$toml" --cases /heap/tests/smoke \
    --lang java,kotlin,javascript,typescript,csharp --cpu 1
done
```
変更後は heap の行がすべて OK になる。変更前の languages.toml では heap の行がふつう NG になり、備考の実測値がホストの RAM による既定値（同じ言語・同じ上限で judge-0 と judge-2 の差が出るはず）。下の表には、どちらも備考のバイト数を書く（変更後は judge-0 と judge-2 で同じになるはず）。

| 言語 | 上限 | judge-0 変更前 | judge-0 変更後 | judge-2 変更前 | judge-2 変更後 |
|---|---|---|---|---|---|
| java | 512 / 1024 / 3072 | | | | |
| kotlin | 512 / 1024 / 3072 | | | | |
| javascript | 512 / 1024 / 3072 | | | | |
| typescript | 512 / 1024 / 3072 | | | | |
| csharp | 512 / 1024 / 3072 | | | | |
