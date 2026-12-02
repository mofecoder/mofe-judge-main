# 本番の切り替えの手順（S9b で作成、S9c で使う）

旧ジャッジ（今のサーバ）から新しい worker（go-judge、GCE の judge-1 と judge-2）へ、段階 1〜4 で移す。決定の理由は decisions.md の「新旧の並行運用」と「インフラ」、サーバの準備は [deploy.md](deploy.md)。段階 1 はメンテナンスの手順書（https://claude.ai/artifact/775cuWr3dDaxve3VvLpmcy）の当日 9〜11 で行い、手順書と食い違うときは手順書を正とする。
**本番の操作はすべてユーザーの確認を取ってから行う。** 各段階は「前提の確認 → 操作 → 確かめる SQL」の順。

- 手で流す SQL は `NOW()` ではなく `UTC_TIMESTAMP()` を使う（Rails と worker は UTC で書くが、mysql クライアントのセッションはサーバの time_zone のまま）。
- 新しい worker の id は `judge-1`（2台目は `judge-2`）。下の SQL の `('judge-1','judge-2')` は台数に合わせる。

## 旧ジャッジの言語
旧ジャッジの `LANG_CMD` のキー（= languages.toml の active な言語の alias。19 個）。下の SQL の `(…旧ジャッジの言語…)` はこれに置き換える。languages.toml を変えたら出し直す:
```sh
cargo run -- languages legacy-langs --sql          # judge のリポジトリで
# サーバでは: docker compose run --rm -T shadow languages legacy-langs --sql --languages /usr/local/share/mofe-judge/languages.toml
```
2026-11-29（judge 46050f3 の languages.toml）の一覧:
```
'cpp23_gcc:12.2.0','cpp20_gcc:12.2.0','c17_gcc:12.2.0','fortran:12.2.0','python:3.12.4','pypy310:7.3.16','java:17.0.11','kotlin:2.0.0','go:1.22.5','cs_dotnet:8.0','rust:1.79.0','ruby:3.3.2','nim:2.0.8','crystal:1.12.2','perl:5.36.0','raku:2022.12','bash:5.2.15','text_cat:9.1','dc:1.4.1'
```

## 確かめる SQL（どの段階でも使う）
```sql
-- (Q1) 旧ジャッジの受け持ち: 旧ジャッジの言語のジャッジ待ちとジャッジ中
SELECT status, COUNT(*) FROM submissions
WHERE deleted_at IS NULL AND status IN ('WJ','WR','CP','WIP') AND lang IN (…旧ジャッジの言語…)
GROUP BY status;

-- (Q2) 新しい worker の受け持ち: それ以外の言語のジャッジ待ちとジャッジ中（ジャッジ中は judge_token がある）
SELECT status, judge_token IS NOT NULL AS leased, COUNT(*) FROM submissions
WHERE deleted_at IS NULL AND status IN ('WJ','WR','CP','WIP') AND lang NOT IN (…旧ジャッジの言語…)
GROUP BY status, leased;

-- (Q3) 旧ジャッジが取り残した CP / WIP（judge_token が無く、1 時間以上前から変わっていない）
SELECT id, lang, status, updated_at FROM submissions
WHERE status IN ('CP','WIP') AND judge_token IS NULL AND deleted_at IS NULL
  AND updated_at < UTC_TIMESTAMP(6) - INTERVAL 1 HOUR
ORDER BY id;

-- (Q4) 新しい worker の IE（直近 1 日）。Discord にも届いている
SELECT id, lang, problem_id, judge_worker, updated_at FROM submissions
WHERE deleted_at IS NULL AND status = 'IE' AND judge_worker IN ('judge-1','judge-2')
  AND updated_at > UTC_TIMESTAMP(6) - INTERVAL 1 DAY
ORDER BY id DESC;

-- (Q5) 新しい worker の状態（heartbeat は 30 秒ごと。ago が 90 を超えたら止まっている）
SELECT id, image_tag, slots, bench_ms, accepting, started_at, heartbeat_at,
       TIMESTAMPDIFF(SECOND, heartbeat_at, UTC_TIMESTAMP(6)) AS ago
FROM judge_workers ORDER BY id;
```
- (Q3) の取り残しを WR に戻す（旧ジャッジが動いているうちに。WR なら旧ジャッジが `testcase_results` を消してからジャッジし直す）。id は (Q3) の結果を確かめてから書く:
  ```sql
  UPDATE submissions
  SET    status = 'WR', judge_token = NULL, lease_until = NULL, judge_attempts = 0
  WHERE  id IN (…) AND status IN ('CP','WIP') AND judge_token IS NULL AND deleted_at IS NULL;
  ```
  旧言語（旧ジャッジの言語でも新しい key でもない lang）の取り残しは新しい worker が取って IE にする（今と同じ）。WR に戻しても同じ提出がまた取り残されたら、旧ジャッジが止まる原因の提出とみなして `status = 'IE'` にする。

## 段階 1: 前提（利用者から見て今と同じ）
**前提の確認**
- DB が MySQL 8.4 に移っている（手順書の当日 4〜8: dump、DEFINER の除去、import、utf8mb4 への変換、件数の照合）。dump は `--default-character-set=utf8mb4` で取る（utf8 では絵文字が `?` になる。S9c の A3）。
- `mofe.cnf` に旧ジャッジのための `init_connect` がある（deploy.md の 7。無いと旧ジャッジのジャッジが失敗する。S9c の A1）。

**操作**
1. backend の feature/go-judge をデプロイし、migration（S5 の 2 本、S7b の 1 本）を流す。環境変数は `MOFE_JUDGE_LANGUAGES=old`（デフォルト。設定しなくてよい）。
2. frontend の feature/go-judge を同時にデプロイする（S8 以降の backend は active な key しか受け付けない。`NUXT_PUBLIC_DEBUG_SUBMISSION` は false のまま）。
3. 旧ジャッジを legacy/coexist（e45cc7b）のバイナリに入れ替え、新しい MySQL（`<BACKEND_PRIV_IP>`、平文）につなぎ直す（deploy.md の 7。ジャッジ中の提出が無いときに止めて起動する）。

**確かめる**
```sql
SHOW COLUMNS FROM submissions WHERE Field IN ('judge_token','judge_worker','lease_until','judge_attempts','output_capture');
SHOW COLUMNS FROM testcase_results LIKE 'outputs';
SHOW CREATE TABLE judge_workers;
SELECT id, lang, status, updated_at FROM submissions ORDER BY id DESC LIMIT 20;   -- 新しい提出がジャッジされている
```
- 提出画面の言語一覧が今と同じ（old）。適当な問題に旧ジャッジの言語で提出してジャッジされる（AC、WA、CE）。CP の提出の `updated_at` がジャッジのたびに進む（legacy/coexist）。
- 旧ジャッジのユーザーで `SELECT CURRENT_USER(), @@SESSION.sql_mode;` の sql_mode が空（`init_connect`）。

## 段階 2: 新しいサーバ（新しい worker は旧ジャッジの言語を取らない）
**前提の確認**
- 段階 1 が済んでいる（旧ジャッジが legacy/coexist）。
- deploy.md の 1〜6 が済んでいる（GCE の VM、shutdown script と止まる順番（drop-in と daemon.json）、`/etc/mofe-judge` のファイルと `db-ca.pem`、出力のバケット、Discord、Healthchecks.io、worker と shadow のユーザー（手順書の当日 10））。
- `.env` が `MOFE_WORKER_LEGACY_JUDGE=true`、`MOFE_DB_WORKER_ID=judge-1`、`WORKER_TAG` が S9c の B を含むイメージ（SIGTERM で `/run` を待たない。PROGRESS.md）。

**操作**
1. Cloud Scheduler の `judge-1-keepalive` を有効にする。
2. `docker compose pull && docker compose up -d`（deploy.md の 8）。
3. ログに「旧ジャッジと並べて動かす（旧ジャッジの言語の提出は取らない） langs=…（19 個）」「worker を起動した slots=[1, 2, 3]」「起動時ベンチマーク bench_ms=…」が出る。DB のエラー（証明書など）が出ないこと。
4. **Spot の回収を再現する**: `gcloud compute instances stop judge-1 --zone=<ZONE>` を送る。この段階の新しい worker はほとんどジャッジしないので、ジャッジ中でなくてよい（ジャッジ中の提出がジャッジ待ちに戻ることは e2e の `STOP=1` で確かめてある。ジャッジ中だったなら、WJ、`judge_token` が NULL、`judge_attempts` は数え続ける）。
   - journal に shutdown script が dockerd より先に流れた跡がある（`journalctl -b -1 -u google-shutdown-scripts -u docker` で、`docker compose stop` の後に docker が止まっている）。
   - Cloud Scheduler で 5 分以内に起動し直し、worker が `restart: always` で立ち上がって（`docker compose ps` が up）ジャッジを続ける。
   - 動いている VM に `gcloud compute instances start` を送っても何も起きない。
5. **judge-2 を確かめる**（段階 3 の前に一度）: deploy.md の「judge-2 の運用」の「始まる 30 分前」で起動し、(Q5) に 2 台が並び、`bench_ms` の差が小さいことを見てから、「終わった後」で止める。
6. shadow 比較（下）。

**確かめる**: (Q5) に `judge-1` があり、`ago` が 30 前後。Healthchecks.io が up。(Q1) の件数が今までどおり減っていく（旧ジャッジがジャッジしている）。(Q2) は旧言語と未知の lang の提出だけ（あれば新しい worker が IE にし、(Q4) と Discord に出る。今と同じ動き）。

### shadow 比較
新しい worker はこの段階ではほとんどジャッジしない（新しい言語はまだ出ていない）ので、同じサーバで動かしてよい。`SHADOW_SLOTS` を空にすると worker と同じコアを使う。

1. **範囲を選ぶ**: 直近の提出から（言語と問題の偏りが今に近い）。例えば直近 3 か月:
   ```sql
   SELECT MIN(id), MAX(id), COUNT(*) FROM submissions
   WHERE deleted_at IS NULL AND created_at >= UTC_TIMESTAMP() - INTERVAL 3 MONTH;
   ```
   1 件あたり「コンパイル ＋ ケース数 × 実行時間」かかる（slot 数だけ並べる）。最初は 1,000 件ほどで流して時間を見積もる。
2. **流す**（`--out` は追記。止めても書いたところまでは残る）:
   ```sh
   cd /opt/mofe-judge
   sudo docker compose run --rm -T shadow shadow --from 120000 --to 135000 --out /shadow/run1.jsonl 2> /var/lib/mofe-judge/shadow/run1.log
   ```
   長く流すなら tmux か `nohup … &` の中で。Ctrl-C（SIGTERM）で止めると、ジャッジ中の提出は書かずにやめ、ログの最後に「続きは --from N で再開する」が出る。続きは同じ `--out` に `--from N` で流す（同じ id が2回あっても report は後のものを使う）。
3. **レポート**: 受け入れのリストを置いてから分ける（「それ以外」が 1 件以上なら終了コード 1）:
   ```sh
   sudo cp docs/go-judge/shadow-accepted.toml /var/lib/mofe-judge/shadow/     # judge のリポジトリから
   sudo docker compose run --rm -T --entrypoint sh shadow -c \
     'mofe-judge-worker shadow-report /shadow/*.jsonl --accept /shadow/shadow-accepted.toml' > report.md
   ```
   JSONL を手元に持ってきて `cargo run -- shadow-report run1.jsonl --accept docs/go-judge/shadow-accepted.toml` でもよい。
4. **分け方**（decisions.md の「shadow の差分の分け方」）: 比べない（旧の status が IE / WJ / WR / CP / WIP、旧言語、テストケースが変わった）、エラー、一致、実行環境（A1、A2、A3、A5、min）、言語のバージョン（A7、言語ごと）、それ以外。
   - **エラー**（go-judge や GCS の失敗）: 一覧の id を `--from` / `--to` で流し直す。
   - **それ以外**: 1 件ずつ、旧と新の結果（JSONL の `old.cases` と `new.cases`、`new.compile_error`）を見て原因を調べる。worker の問題なら直す。受け入れるなら `shadow-accepted.toml` に id、分類、理由を書く（例: 未定義動作で AC → WA は A7、テストケース間のファイルに頼る解答は A5）。
   - **完了の条件（S9c）**: 「それ以外」が 0 件。A7 の言語ごとの件数と時間の比（新 / 旧の中央値）を PROGRESS.md に残す（段階 4 の後のリジャッジの影響の大きさ）。
5. 終わったら読み取り専用のユーザーを消す（`DROP USER 'mofe_shadow'@'<JUDGE1_IP>';`）。

## 段階 3: 並行運用の開始（新しい言語が出る）
**前提の確認（順番の注意）**
- 旧ジャッジが legacy/coexist になっている（段階 1）。古いままだと新しい言語の提出を取って IE にする。
- 新しい worker が `legacy_judge = true` で動いている（段階 2。ログの「旧ジャッジと並べて動かす」）。false だと旧ジャッジの言語の提出を新しいコンパイラでジャッジする。
- shadow 比較の「それ以外」が 0 件。

**操作**
1. backend を `MOFE_JUDGE_LANGUAGES=both` にして再起動する。
2. frontend を `NUXT_PUBLIC_DEBUG_SUBMISSION=true` にしてデプロイする。

**確かめる**
- 提出画面に新しい言語と「【旧】」の言語が並ぶ。新しい言語で提出すると `judge_worker = 'judge-1'` でジャッジされる。【旧】の言語は旧ジャッジ（`judge_worker` が NULL）。
  ```sql
  SELECT id, lang, status, judge_worker, updated_at FROM submissions ORDER BY id DESC LIMIT 20;
  ```
- デバッグ提出（writtenTasks にある問題か contest.isAdmin）で出力が見える（`testcase_results.outputs` と出力のバケット）。
- (Q2) の WJ が溜まらない、(Q4) が増えない、(Q5) の `ago` が 30 前後。

## 段階 4: 並行運用の終わり（旧ジャッジを止める）
**操作**
1. backend を `MOFE_JUDGE_LANGUAGES=new` にして再起動する（旧ジャッジの言語では新しく提出できなくなる）。
2. (Q1) の WJ / WR が 0 件になるまで待つ（旧ジャッジがジャッジし終える）。
3. (Q3) の取り残しを数え、あれば上の SQL で WR に戻す。旧ジャッジがジャッジし終えるまで待つ。
4. 「(Q1) の WJ / WR が 0 件、かつ (Q3) の条件から `updated_at` の条件を外した CP / WIP（`judge_token IS NULL`）が 0 件」になったら、旧ジャッジを止める。
   ```sql
   SELECT COUNT(*) FROM submissions WHERE status IN ('CP','WIP') AND judge_token IS NULL AND deleted_at IS NULL;
   ```
5. Healthchecks.io を一時停止し、`.env` を `MOFE_WORKER_LEGACY_JUDGE=false` にして `docker compose up -d worker`。以後、旧 innerName の提出のリジャッジも新しい worker が新しいコンパイラでジャッジする（S8 の決定。影響の大きさは shadow の A7 の件数）。

**確かめる**: ログに「旧ジャッジと並べて動かす」が出ない。(Q1) の WJ / WR を新しい worker が取る（リジャッジしたときなど）。(Q4)、(Q5)。

## ロールバック
### 段階 3 の後
1. backend を `MOFE_JUDGE_LANGUAGES=old` に戻す（新しい言語が一覧から消える。frontend は前回の言語を旧ジャッジの項目に読み替える）。
2. 新しい言語のジャッジ待ちは、新しい worker が動いていればジャッジされる。新しい worker を止めるなら WJ のまま残る（旧ジャッジではジャッジできない）。直してから新しい worker でジャッジするか、`status = 'IE'` にする。

### 段階 4 の後
1. Healthchecks.io を一時停止し、新しい worker を止める（`docker compose stop worker`）。
2. 新しい worker がジャッジに関わった旧ジャッジの言語の提出を WR にする（decisions.md の「ロールバックで旧ジャッジに渡す提出」。旧ジャッジは WR のときだけ `testcase_results` を消す）:
   ```sql
   UPDATE submissions s
   SET    s.status = 'WR', s.judge_token = NULL, s.lease_until = NULL, s.judge_attempts = 0
   WHERE  s.deleted_at IS NULL
     AND  s.lang IN (…旧ジャッジの言語…)
     AND  (s.judge_token IS NOT NULL
           OR (s.status = 'WJ' AND EXISTS (SELECT 1 FROM testcase_results r WHERE r.submission_id = s.id)));
   ```
3. 旧ジャッジ（legacy/coexist）を起動する。
4. `.env` を `MOFE_WORKER_LEGACY_JUDGE=true` にして `docker compose up -d worker`。
5. backend を `old` か `both` にする。
