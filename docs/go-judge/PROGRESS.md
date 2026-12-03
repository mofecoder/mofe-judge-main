# go-judge 移行の進捗
計画: https://claude.ai/artifact/EVmcFLHE92hJwVq6SuGj4t
記録（S0〜S7c のメモの全文、計画 第4版までの節）: https://claude.ai/artifact/NkX2EGyhq8SCVBUkDNiwBm
インフラ要件（新しいジャッジサーバ。別のチャットで議論する用）: https://claude.ai/artifact/Wk9CUXGsXHbJXbALyYfnnW
メンテナンスの手順書（DB 移行、Cloudflare、新ジャッジ。S9c の本番の作業はこれを正とする）: https://claude.ai/artifact/775cuWr3dDaxve3VvLpmcy

| 段階 | 状態     | 完了日     | コミット                          |
|------|----------|------------|-----------------------------------|
| S0   | 完了     | 2026-11-26 | judge 6d8646b / backend 82d6b5f（master から分岐のみ） |
| S1   | 完了     | 2026-11-26 | judge 53d6d08 |
| S2   | 完了     | 2026-11-26 | judge 52a880c..a4576bc（記録はこの次のコミット） |
| S3   | 完了     | 2026-11-27 | judge 5d65922（images.yml run 45845742001） |
| S4   | 完了     | 2026-11-27 | judge 95861d4..d184f42（images.yml run 45946334781） |
| S5   | 完了     | 2026-11-27 | backend e0b0df4, c7b8645 |
| S6   | 完了     | 2026-11-27 | judge 8fdaed5 |
| S7   | 完了     | 2026-11-27 | judge 20f662f..284bd45（e2e.yml run 45963364584） |
| S7b  | 完了     | 2026-11-28 | judge 22369ba..a0ef768（e2e.yml run 46045170011） / backend eb4252b..cfdee44 / frontend 7c53f4a..3355c82 |
| S7c  | 完了     | 2026-11-28 | judge 66d7b64..c1f2408（e2e.yml run 46111571710） |
| S8   | 完了     | 2026-11-28 | judge 750f809 / backend 0fd28bd / frontend 4c33449 |
| S8b  | 完了     | 2026-11-28 | judge 85edf31（e2e は Mac の 18 件） / judge legacy/coexist dec90ba / backend 51ce958 / frontend cfd0eca |
| S9a  | 完了     | 2026-11-29 | judge 46050f3（e2e.yml run 46161797479、worker.yml run 46161797218） / legacy/coexist e45cc7b |
| S9b  | 完了     | 2026-11-29 | judge ebdfb9b..3a6549d（e2e.yml run 46166851064、worker.yml run 46166851083。イメージ `mofe-judge-worker:sha-3a6549d`） |
| S9c  | 段階 3（並行運用中、本番。`MOFE_JUDGE_LANGUAGES=both`、worker は `legacy_judge = true`） | （本番の日付は未記入） | 準備: judge a8fd176（deploy.md の 7）、4dfd4da（B4/B5）、bb73a2b（B6〜B8、文書。e2e.yml run 46177752624、worker.yml run 46177752692。イメージ `mofe-judge-worker:sha-bb73a2b`） / backend eff75fc（Ruby 4.0.10） |
| S10  | 完了（本番デプロイ済み。本番のイメージのタグは未記入） | 2026-12-01 | judge 55a7a47..93f1c85（e2e.yml run 46456806793、worker.yml run 46456806940。イメージ `mofe-judge-worker:sha-93f1c85`） / backend 17a50a1（migration）、f17e6a0（API と削除） |
| S11  | 完了（並行運用のコードは段階 4 の後に消す。下の「段階 4 の後に消すもの」） | 2026-12-02 | judge（旧ファイルの削除と README。この次のコミット） |
| S12  | 本番デプロイ済み（backend と judge-1。judge-2 は次に起動したとき、frontend は実装の後） | 2026-12-03 | judge 5050f3e..35ce0e2（e2e.yml run 46842612644、worker.yml run 46842612876。イメージ `mofe-judge-worker:sha-35ce0e2`） / backend 033adeb（migration）、51c844d（API） |

## 後の段階で使う情報
- go-judge は v1.14.2。sandbox イメージは `ghcr.io/mofecoder/mofe-judge-sandbox:sha-7aa3f05`（26 言語、展開後 2.2 GB。下の「言語の更新と追加」）。**今の本番は `sha-d184f42`**（19 言語）。GCC は `mofe-toolchain-gcc:16.2.0`。
- dev-sandbox（C++ と Python だけ）: `docker compose -f compose.dev.yaml up -d --build`（5050 番、`-src-prefix=/cache`）。`cargo run -- smoke --gojudge http://localhost:5050 --lang cpp23,python`。
- 結合テスト: `tools/gen-test-certs.sh && docker compose -f compose.test.yaml up -d --wait`（mysql:8.4、TLS）のあと `MOFE_TEST_DB_URL=mysql://root:root@127.0.0.1:3307/mofe_test MOFE_TEST_GCS_ENDPOINT=http://127.0.0.1:4443 cargo test`（今 255 件。db_tls の 4 件を含む）。クエリを変えたら `cargo sqlx prepare -- --all-targets`（sqlx-cli 0.9.1）。
- e2e: `SANDBOX=dev SHADOW=1 STOP=1 RESILIENCE=1 tools/e2e.sh`（Mac、提出 34 件（S12 で 12 件足した） ＋ shadow ＋ 止め方 ＋ DB の再接続。e2e.yml も全部付ける。`SHADOW=1` で verify の後に shadow → shadow-report を流し、「それ以外」0 件と DB が変わらないことを確かめる）。x86_64 は e2e.yml（`SANDBOX=prod`）。最後に通った run は https://github.com/mofecoder/mofe-judge-main/actions/runs/46166851064 （3a6549d、18 件、通知 1 通、fileId 0 件、bench_ms 277、shadow はジャッジ 17 件・比べない 1 件（IE）・「それ以外」0 件で DB は変わらない）。CI ランナーの bench_ms は 180〜280 で、本番の値とは別物。
- backend の migration（feature/go-judge）: S5 `db/migrate/20261126151036_add_judge_lease_to_submissions.rb`、`20261126151037_create_judge_workers.rb`、S7b `20261128120000_add_output_capture.rb`。**`tests/schema/schema.sql` は仮**（S9c。backend の開発 DB（migration 20261128120000 まで）を mysql:8.4 で CONVERT TO してから `tools/dump-schema.sh` で作った）。移行の後に本番の `mysqldump --no-data` で `tools/dump-schema.sh --from` を流して差し替える（deploy.md の 6）。`bin/rails test`（`docker compose exec -T app bundle exec rails test`）は 543 件（MySQL 8.4 で、schema.rb のままと CONVERT TO の後の両方で通る）。
- backend は Ruby 4.0.10（eff75fc。手順書の OS のアップグレードで rbenv に入れるバージョン）。
- **backend eff75fc、frontend cfd0eca、judge legacy/coexist e45cc7b を push 済み（マージはしていない）。S5、S7b、S8、S8b とも本番には未デプロイ。**
- backend は active な項目の key だけを受け付ける（S8）が、`MOFE_JUDGE_LANGUAGES=old`（デフォルト）なら旧 innerName が旧ジャッジの項目の key なので、今の本番の frontend とも組める（S8b）。言語を変えたら judge で `languages.json` を作り直し、`tools/sync-languages.sh ~/develop/mofe/backend`。並行運用中は languages.toml の alias を変えない（`legacy_langs_match_legacy_judge` が落ちる）。
- 旧ジャッジ（legacy/coexist）のビルド: sqlx 0.7.1 は `SQLX_OFFLINE` で使える `.sqlx/` が無いので、今までどおり `DATABASE_URL` のある環境で `cargo build --release`（x86_64、ユーザーが行う）。Mac の確認は `DATABASE_URL=mysql://root:root@127.0.0.1:3307/mofe_test cargo check`（rustc 1.100.0。submodule の cafecoder-docker-rs が要る）。MySQL 8.4 へのつなぎ方（平文、caching_sha2_password、`init_connect` で sql_mode を空に）は deploy.md の 7（S9c の A1 で mysql:8.4.13 につないで確かめた）。cafecoder-docker-rs は今の rustc では依存の `time` 0.1 がビルドできない（1.79 ならできる。ジャッジ用イメージは作り直さない）。
- **S9 の切り替えの順番は [cutover.md](cutover.md)**（本番の操作はすべてユーザーの確認を取る）。要点: 段階 1 で migration、backend と frontend（`old`）、旧ジャッジを legacy/coexist に → 段階 2 で新しい worker（`legacy_judge = true`、`judge-1`）と shadow 比較（「それ以外」0 件まで） → 段階 3 で backend `both`、frontend のデバッグ提出 → 段階 4 で backend `new`、旧ジャッジの言語の WJ / WR と取り残しの CP / WIP が 0 件になったら旧ジャッジを止め、worker を `legacy_judge = false` に。3 より前に、必ず旧ジャッジの入れ替えと `legacy_judge = true` を済ませる。ロールバックの SQL は `status = 'WR'`（cutover.md）。
- サーバの準備とデプロイは [deploy.md](deploy.md)（GCE の judge-1（Spot）と judge-2（オンデマンド）、止まる順番（`deploy/gce/`）、`deploy/compose.yaml`、`/etc/mofe-judge` のシークレットのファイルと `db-ca.pem`、出力のバケット、通知、worker と shadow の DB ユーザー（REQUIRE SSL）、旧ジャッジの入れ替え）。
- **shadow 比較**（S9b）: `mofe-judge-worker shadow --from <id> --to <id> [--out <file>]`（DB には書かない。読み取り専用のユーザーで動かす。`--out` は追記、Ctrl-C で止めるとログに再開の `--from`）→ `mofe-judge-worker shadow-report <jsonl>... --accept docs/go-judge/shadow-accepted.toml`（Markdown。「それ以外」が 1 件以上なら終了コード 1）。サーバでは `docker compose run --rm -T shadow shadow …`（cutover.md の段階 2）。JSONL の形は `src/shadow/mod.rs` の `ShadowLine`、分け方は decisions.md の「shadow の差分の分け方」。
- 旧ジャッジの言語の一覧: `cargo run -- languages legacy-langs --sql`（19 個。cutover.md の SQL に貼る）。
- worker のイメージ: `ghcr.io/mofecoder/mofe-judge-worker:sha-<7桁>`（worker.yml の `image` job。push のたび）。S9c の準備の後は `sha-bb73a2b`（上の「S9c の準備」）。最初のイメージは `ghcr.io/mofecoder/mofe-judge-worker:sha-3a6549d`（digest `sha256:4fdad825104ac30fdccbcc66d5cc41e8bf278c3c5244dcd91a8d45e9c597de62`、https://github.com/mofecoder/mofe-judge-main/actions/runs/46166851083 ）。
- 手元の frontend の dev サーバは `.env.local`（手元の backend の 3000 番）。`.env` は本番の API を向いている。`pnpm lint` は `eslint --fix` なので、関係ないファイル（ContestSidebar.vue の disable コメント）を書き換えることがある。
- frontend の `pnpm lint` には既存の警告が 10 件ある（増えていなければよい）。`.vue` の型チェック（vue-tsc）は入っていない。
- 手元で通知を試すときの webhook と ping の URL は `~/.config/mofe-judge/notify-check.env`（リポジトリの外）。
- 手元で backend から GCS を使うときは `MOFE_GCS_ENDPOINT`（fake-gcs）を必ず付ける（無いと本番のバケットにつながる）。

## 段階 4 の後に消すもの
S11 で旧ジャッジのファイル（cafecoder-docker-rs、scripts、stab、test_db、rm_containers.sh）は消した。並行運用のためのコードは、段階 4（backend `new`、旧ジャッジを止め、worker を `legacy_judge = false`）が済んでロールバックしないと決めてから消す。関数や項目の名前で書く（行は変わるため）。
- **`[worker] legacy_judge`**
  - `src/config.rs`: `WorkerConfig::legacy_judge`、`MOFE_WORKER_LEGACY_JUDGE` の読み込み、テストの `legacy_judge`。
  - `src/worker.rs`: `config.worker.legacy_judge` で `Db::excluding_langs` を呼ぶところ。
  - `src/db/mod.rs`: `Db::excluded_langs`（フィールドとメソッド）、`Db::excluding_langs`。`src/db/acquire.rs` の `try_take_status` と `src/db/queue.rs` の `queue_snapshot` の `AND (? = '' OR FIND_IN_SET(lang, ?) = 0)`（SQL を変えるので `cargo sqlx prepare -- --all-targets` も流す）。
  - `deploy/compose.yaml` と `deploy/example/compose.env` の `MOFE_WORKER_LEGACY_JUDGE`。deploy.md の 8 の「`legacy_judge` を変える」。
  - テスト: `tests/db_lease.rs` の `legacy_judge_skips_legacy_langs`、`code_tests_are_not_excluded_by_legacy_langs`、`tests/db_judge.rs` の `queue_snapshot_skips_excluded_langs`。
- **shadow 一式**
  - `src/shadow/`（`mod.rs`、`report.rs`）、`src/lib.rs` の `pub mod shadow`、`src/main.rs` の `Shadow` と `ShadowReport`。
  - `src/db/shadow.rs` と `src/db/mod.rs` の `ShadowSubmission`、`ShadowTestcaseResult`。`tests/db_judge.rs` の `shadow_reads_submissions_and_results`。
  - `src/judge/pipeline.rs` の `method_for` と `src/worker.rs` の `build_judge` のコメント（shadow でも使う、の部分）、`worker::sweep_gojudge_files` の shadow の注意。
  - `deploy/compose.yaml` の `shadow` サービス、`deploy/example/shadow.env`、`deploy/example/compose.env` の `SHADOW_SLOTS`。本番の `/var/lib/mofe-judge/shadow` と `/etc/mofe-judge/shadow.env`。
  - `tools/e2e.py` の `shadow` と `shadow_grant_sql`、`tools/e2e.sh` の `SHADOW`、e2e.yml の `SHADOW: 1`、`.gitignore` の `/tests/e2e/.shadow.jsonl`。
  - `docs/go-judge/shadow-accepted.toml`。DB の `mofe_shadow` ユーザー（`DROP USER`。deploy.md の 6）。
- **`languages legacy-langs`**: `src/main.rs` の `LegacyLangs`、`src/lang/mod.rs` の `LanguagesFile::legacy_langs`、`tests/languages.rs` の `legacy_langs_match_legacy_judge` と旧ジャッジの `LANG_CMD` を写した定数。
- **alias の旧ジャッジの項目**: languages.toml の alias の `compile_command`、`run_command`、`libraries`、`src/lang/mod.rs` の `Alias` のそのフィールドと `export_json` の出力、`tests/languages.rs` の期待値。alias の `lang` と `name` は過去の提出の表示に使うので残す。
- **docs**: `cutover.md`、deploy.md の 7（旧ジャッジの入れ替え）、decisions.md の「新旧の並行運用」「shadow 比較とデプロイ」「shadow の差分の分け方」と DB の「旧ジャッジと MySQL 8.4」（A1〜A7 の表は A7 の言語ごとの件数をこのファイルに残してから消す）。README の `legacy-langs` と `shadow` の行。
- **backend と frontend**（それぞれのリポジトリ）: backend の `MOFE_JUDGE_LANGUAGES` の `old` / `both` と旧ジャッジの項目（`legacy: true`）、旧ジャッジの言語のデバッグ提出・TLE ノックアウト・インタラクティブの 422。frontend の `Language.legacy`、【旧】と「旧ジャッジでジャッジします。」の表示、localStorage の `submitLang` の旧ジャッジの項目の扱い。

## S9c の準備（2026-11-29。本番に入らずに確かめたこと）
- **A1 旧ジャッジ × MySQL 8.4**（mysql:8.4.13、手元）: legacy/coexist と cafecoder-docker-rs のビルド（マクロが DB につなぐ）と、確保 → CP / WIP → 結果と testcase_results の書き込み → CE の一時テストが通る。caching_sha2_password の完全認証（`FLUSH PRIVILEGES` の後）は平文のまま通り、`Ssl_cipher` は空、`ssl-mode=required` はエラー。mysql_native_password の回避策でも通る。**cafecoder-docker-rs が `testcase_results.score` に文字列 `'NULL'` を入れるので、strict の sql_mode では 1366 で失敗する** → 手順書の `mofe.cnf` に `init_connect` を足す提案（deploy.md の 7）。
- **A2 backend × MySQL 8.4**: `bin/rails test` は schema.rb のままでも、CONVERT TO の後でも 543 件通る（Ruby 4.0.10 でも同じ）。直すところは無かった。
- **A3 移行の再現**: mariadb:10.0 → 手順書の当日 4〜8 が通る。**`--default-character-set=utf8` では utf8mb4 のテーブルの絵文字が `?` になる（件数の照合では見つからない）** → `utf8mb4` にする提案。view `all_registrations` は使っていないので扱わない（ユーザーの判断。消すなら段階 1 の後に別の migration で）。
- **B4/B5**: テスト DB は mysql:8.4（TLS、文字コードは `mofe.cnf` と同じ）。e2e の worker と shadow は REQUIRE SSL のユーザーで `verify_identity`（手順書の権限で足りる）。`tests/db_tls.rs` の 4 件。
- **B6 止め方**（e2e の `STOP=1`、Mac）: `docker compose stop -t 25 worker` で止まるまでの秒数は、長いコンパイル（約 16 秒）の途中で 17.2 秒 → **0.2 秒**、長い実行（TL 10 秒）の途中で 7.1 秒 → **0.2 秒**（前 = 4dfd4da、後 = この変更）。どちらも WJ に戻り（judge_token NULL、judge_attempts 1）、起動し直した後にジャッジし終えた。実行中の `/run` を捨てると提出の stdout の fileId が 1 つ残るが、起動し直した worker が消す（その後 0 件）。
- **B7 DB の再接続**（e2e の `RESILIENCE=1`、Mac。戻ってからジャッジし終えるまでの秒数、前 → 後）: `restart` 10〜86 → 11、`pause` 60 秒 16〜19 → 47、その時点の接続を iptables で黙って捨てる 59 → 36。**前も後もすべて回復した**（sqlx の取り出し前の ping と acquire_timeout で戻る）。`pause` は止まっている間のパケットがたまって unpause の後に届くので、黙って切れる回線の再現にはならない。30 秒の操作のタイムアウト（`DbError::Timeout`）は、どの回でも出なかった。今回の変更は、GCE の 10 分の切断より前に使っていない接続を閉じる `idle_timeout` 4 分が主で、操作のタイムアウトは保険。
- **x86_64**（bb73a2b。e2e.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46177752624 、AMD EPYC 9V45、bench_ms 192）: 18 件、shadow「それ以外」0 件。STOP は長いコンパイル 0.1 秒、長い実行 0.1 秒で止まり、どちらも WJ に戻って起動し直した後にジャッジし終え、fileId 0 件。RESILIENCE は restart 8 秒、pause 45 秒、黙って捨てる 103 秒で回復（操作のタイムアウトは 0 回）。worker.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46177752692 （check、integration（mysql:8.4、db_tls を含む）、image）が成功。
- **/languages の【旧】の項目**: S8b では旧ジャッジの言語のコマンドとライブラリを出していなかった（今の本番は `old` なので全部の言語がそう）。languages.toml の active な言語の alias に旧ジャッジのコマンド（main の `src/lang_cmd.rs`）と S8 より前のライブラリを持たせ、backend の `old` / `both` の項目に出す（judge、backend、frontend の feature/go-judge。本番には backend と frontend のデプロイが要る。worker はジャッジが変わらないので入れ替えなくてよい）。
- **restart: always**: 手元（Docker Desktop 4.100）で、`docker compose stop` の後に `docker desktop restart` すると unless-stopped は戻らず、always は戻ることを確かめた。
- **残っていること**: 本番の `mysqldump --no-data` で schema.sql を差し替える（deploy.md の 6）。GCE での止まる順番（drop-in と daemon.json）と Spot の回収の確認（cutover.md の段階 2）。x86_64 の e2e.yml（STOP、RESILIENCE）の結果。GCE で使う worker のイメージは `ghcr.io/mofecoder/mofe-judge-worker:sha-bb73a2b`（manifest list `sha256:ff62e6785ad5f7aa8d704216ce764a5048c438c4751ff317e1765161649cb6d0`。SIGTERM で `/run` を待たない最初のイメージ。deploy/example/compose.env と手順書の `WORKER_TAG`）。

## S10 コードテスト（2026-11-30。S9c の本番より先に開発する。本番へのデプロイは S9c の後）
- **段階 A**（DB に触れない部分）を済ませた: go-judge の実機確認（gojudge-facts.md の「コードテストの出力」。stderr も `pipe: true` の collector のまま copyOutCached にでき、Content-Length が元の大きさ、メモリに数えられない）、`pipeline::compile_source`（提出と共有）、`request::code_test_run`、`judge::code_test`、IE の通知の種類（`notify::JobKind`）。backend への依頼は decisions.md の「コードテスト」。
- **段階 B** を済ませた（backend 17a50a1 の migration を開発 DB に当てて `tools/dump-schema.sh`。依頼と列、index、mediumtext が一致）: DB（`LeaseTarget::CodeTests`、確保の順番、`Job` の enum、`CodeTestGaveUp`、`release_code_test`）、`pipeline::judge_code_test`（lease の扱いは `run_leased` で提出と共有）、結合テスト（db_lease 7 件、db_judge 2 件。全体で 231 件）、e2e の `[[code_test]]` 9 件。
- **e2e（Mac、dev-sandbox）**: 提出 18 件とコードテスト 9 件がすべて期待どおり（OK と stdin を返す、100,000 文字を超える stdout は 100,000 文字 / size 150,001、終了コード 3 と SIGABRT の 134、TLE 5,201 ms、OLE の size は NULL、CE、無い言語の IE と通知「IE: コードテスト 9」（リンクなし））。通知 2 通、fileId 0 件、bench_ms 257。SHADOW「それ以外」0 件で DB（code_tests を含む）は変わらない。STOP は 0.2 秒、RESILIENCE は restart 8 秒、pause 43 秒、黙って捨てる 36 秒で回復。
- **x86_64**（93f1c85。e2e.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46456806793 、AMD EPYC 9V74、bench_ms 235）: 提出 18 件とコードテスト 9 件がすべて期待どおり（TLE 5,401 ms）。通知 2 通、fileId 0 件、shadow「それ以外」0 件で DB は変わらない。STOP は 0.2 秒と 0.1 秒、RESILIENCE は restart 86 秒、pause 50 秒、黙って捨てる 109 秒で回復（操作のタイムアウトは 0 回）。worker.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46456806940 （check、integration、image）、gojudge-facts.yml と images.yml も成功。
- **S10 の worker のイメージ**: `ghcr.io/mofecoder/mofe-judge-worker:sha-93f1c85`（manifest list `sha256:24e77f9063521132290dfc6fbb331fef2908d86383d7af16141624ceeb74430a`）。code_tests を見る最初のイメージ。S9c の本番が `sha-bb73a2b` のまま進むなら、S10 のデプロイ（deploy.md の 9）でこれ以降に入れ替える。
- **本番**（S9c の後、ユーザーの確認を取る）: deploy.md の 9（migration → `GRANT SELECT, UPDATE ON code_tests` → worker のイメージ → backend の API と frontend の画面）。

## TLE ノックアウト（2026-12-01。計画の段階の外の新機能）
- judge（worker）を実装した（decisions.md の「TLE ノックアウト」。`judge::knockout`、`pipeline::execute` の `Option<Knockout>`、確保と問題の列、shadow で比べない、e2e の提出 4 件）。backend と frontend はプロンプトを渡して別のセッションで実装する（`docs/go-judge/Claude outputs/tle-knockout-*-prompt.md`。リポジトリには入れていない）。
- `tests/schema/schema.sql` の `tle_knockout` の2列は、S12 で開発 DB から作り直したときに backend の migration と一致した。
- **確かめたこと**: `cargo test` 239 件（`knockout` の単体 7 件、`judge_pipeline` の1件、db_judge と db_lease の列の読み取り）。e2e（Mac、`SANDBOX=dev SHADOW=1`）は提出 22 件とコードテスト 9 件がすべて期待どおり（`knockout` は WA 30 点で 01、02、03、05 だけ実行、ほかの 3 件は 6 件とも実行）。shadow はジャッジ 18 件・比べない 4 件（IE 1、tle_knockout 3）・「それ以外」0 件で DB は変わらない。x86_64（119b2a5。e2e.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46489527026 、AMD EPYC 7763、bench_ms 280）も同じ結果で、shadow「それ以外」0 件、STOP と RESILIENCE も回復。worker.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46489526910 （check、integration、image）と images.yml も成功。イメージ `ghcr.io/mofecoder/mofe-judge-worker:sha-119b2a5` が列を読む最初のイメージ。
- **この変更を含む worker のイメージは migration が要る**（確保の SELECT に列がある）。S9c と S10 のイメージ（sha-bb73a2b、sha-93f1c85）は列を読まないので、そのまま使える。本番は migration → worker → backend と frontend。
- **本番デプロイ済み**（2026-12-02 にユーザーに確認。日付は未記入）。2026-12-02 の時点で judge-1 の `.env` は `WORKER_TAG=sha-71998ce`（TLE ノックアウトを含むイメージ）。

## S12 インタラクティブ（2026-12-02）
- **決めたこと**（ユーザー）: D5 は推奨案（interactor の失敗 → IE、提出の TLE / MLE、interactor の WA、提出の RE、AC）。interactor の点数と status は tout に書く。backend と frontend はプロンプトを渡して別のセッションで実装する（`docs/go-judge/Claude outputs/interactive-{backend,frontend}-prompt.md`。リポジトリには入れていない）。仕様は decisions.md の「インタラクティブ」。
- **段階 A**（gojudge-facts.md の「インタラクティブ」）: tout は `copyOut: ["out.txt?"]` で受け取れ、`copyOutMax` を超えると interactor が File Error（→ worker は IE）。interactor が先に終わると提出は EOF か SIGPIPE、提出が先に終わると書いている interactor が SIGPIPE（→ worker は WA）。flush 忘れは提出が clockLimit で TLE。pipeMapping の proxy は中身が取れるがジャッジ結果を変える（SIGPIPE が TLE になる）ので使わない（`user_stdout` は保存しない）。**コア**: 10^5 往復で同じコア 440〜445 ms、別の物理コア 2,442〜2,542 ms（x86_64、gojudge-facts.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46840034393 ）→ interactor は提出と同じコア。
- **段階 B**（worker）: `JudgeType`、`request::interactive_run`、`judge::method::interactive::decide`、`Stream::Interactor{Stdout,Stderr}`、`pipeline::method_for`。`tests/schema/schema.sql` は backend の migration（033adeb、API は 51c844d）を当てた開発 DB から `tools/dump-schema.sh` で作り直した（手で足した列と一致。ほかに backend 1ba974c の `code_tests.source_size` と `submissions.created_at` の index が入った。`.sqlx` は変わらない）。`cargo test` 254 件。
- **段階 C**（e2e、Mac、`SANDBOX=dev SHADOW=1 STOP=1 RESILIENCE=1`）: 提出 34 件（インタラクティブ 12 件: AC の C++ と Python、WA、TLE（ビジーループ、flush 忘れ）、途中の終了コード 1 は WA、答えた後の終了コード 1 は RE、QLE、部分点 140 と 200、interactor の終了コード 3 は IE と通知、デバッグ提出の 3 ストリーム）とコードテスト 9 件がすべて期待どおり。通知 2 通（IE 2 件をまとめた 1 通とコードテスト）、fileId 0 件、bench_ms 257。shadow はジャッジ 29 件・比べない 5 件（IE 2、TLE ノックアウト 3）・「それ以外」0 件で DB は変わらない。STOP は長いコンパイル 0.2 秒、長い実行 0.2 秒で止まり、どちらも WJ に戻って起動し直した後にジャッジし終え、fileId 0 件。RESILIENCE は restart 8 秒、pause 43 秒、黙って捨てる 38 秒で回復（操作のタイムアウトは 0 回）。
- **x86_64**（35ce0e2。e2e.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46842612644 、AMD EPYC 9V74、bench_ms 223）: 提出 34 件とコードテスト 9 件がすべて期待どおり（インタラクティブの TLE は 1,301 ms と 2,001 ms）。通知 2 通、fileId 0 件、shadow「それ以外」0 件で DB は変わらない。STOP は 0.2 秒と 0.2 秒、RESILIENCE は restart 86 秒、pause 51 秒、黙って捨てる 109 秒で回復。worker.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46842612876 （check、integration、image）、gojudge-facts.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46842612646 、images.yml も成功。**S12 の worker のイメージ `ghcr.io/mofecoder/mofe-judge-worker:sha-35ce0e2`**（judge_type と interactor_path を読む最初のイメージ。migration が要る）。
- **本番**: 2026-12-03 にユーザーがデプロイした（deploy.md の 10）。backend は 51c844d（migration 033adeb）、judge-1 は `WORKER_TAG=sha-35ce0e2`（`.env` で確かめた）。**judge-2 は止まっていて未入れ替え**（次に起動したときに deploy.md の 10 の 3）。**frontend は実装の後**（出したら deploy.md の 10 の 6 で確かめる）。**S12 の worker は列が無いと問題の SELECT で失敗する**ので migration より先に入れ替えない。新しい台を足す手順は https://claude.ai/artifact/3uFQjDVDZC2kduprZ7vED4 。

## 言語の更新と追加、リファクタリング（2026-12-02〜03）
- **judge のコミット**: 5fb19a4（S11）、10774ac（構造のリファクタリング）、165adc8（コメントと表記）、58c7850（lint）、ddc04d7（言語）、7aa3f05（Swift のリンク）。backend 2ba576a、0fdb3fa、15d11db、ffe2124。frontend 82f1b54、ae1dc42。push したのは judge だけ（backend と frontend は未 push）。
- **更新**: GCC 15.3.0 → 16.2.0、Rust 1.100.0 → 1.100.1、AC Library v1.5.1 → v1.6（active な言語だけ。alias は v1.5.1 のまま）、bitarray 3.12.4 → 3.12.5、python-build-standalone 20261124 → 20261201（CPython 3.15.2 のまま）、fake-gcs-server 1.52 → 1.52.3。
- **追加**（active 19 → 26）: PHP 8.6.0、JavaScript（Node.js 26.14.0）、TypeScript（tsc 7.0.2）、C++23 と C17（clang 23.1.7、libc++）、Swift 6.4.3、Zig 0.17.1。注意は decisions.md の「言語」。clang は apt.llvm.org の 23.1.7 が 23.1.8~ のスナップショットに置き換わっていたので、ユーザーの決定で LLVM の公式の tarball にした。
- **x86_64**: images.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46949646829 （GCC 16.2.0 の toolchain は ddc04d7 の run 46934406288 でビルド。sandbox `sha-7aa3f05`、smoke 26 言語 × 4 ケースがすべて OK）。ddc04d7 では Swift だけがリンクで NG（最後のイメージにシステムの gcc が無い）→ 7aa3f05 で `-Xclang-linker --gcc-toolchain=/opt/gcc`。worker.yml（check、lint、integration、image）は ddc04d7 https://github.com/mofecoder/mofe-judge-main/actions/runs/46934406274 と 7aa3f05 https://github.com/mofecoder/mofe-judge-main/actions/runs/46949646751 が成功（worker のイメージ `ghcr.io/mofecoder/mofe-judge-worker:sha-7aa3f05`）。e2e.yml（ddc04d7、古い sandbox `sha-d184f42`）https://github.com/mofecoder/mofe-judge-main/actions/runs/46934406294 は、提出 34 件とコードテスト 9 件、shadow「それ以外」0 件、STOP 0.2 秒、RESILIENCE（restart 86 秒、pause 54 秒、接続を捨てる 91 秒）がすべて OK（AMD EPYC 7763、bench_ms 281）。新しい sandbox `sha-7aa3f05` での e2e.yml（da552b9）https://github.com/mofecoder/mofe-judge-main/actions/runs/46953487472 も成功（提出 34 件とコードテスト 9 件、shadow「それ以外」0 件、STOP、RESILIENCE。AMD EPYC 9V74、bench_ms 229）。
- **Mac の e2e**: リファクタリングの後の 1 回目は verify、shadow、STOP が OK で、RESILIENCE の pause だけ NG（heartbeat が 195 秒止まった。同時に npm のコンテナを動かしていた）。x86_64 では OK なので環境の問題とみた。言語の後の回は Mac のメモリが足りず途中で落ちた（重い検証を同時に動かさないこと）。
- **本番**: 未デプロイ。deploy.md の 11（sandbox と worker を同時に `sha-7aa3f05` 以降に入れ替える → backend → frontend）。backend を先に出すと新しい言語の提出が IE になる。ユーザーの確認を取って行う。
- **残っていること**: Swift と Zig のコンパイル時間と `compile_cores` は、本番か e2e で新しい言語の提出を流して確かめる（smoke の表は実行時間だけ）。

## 本番の状態（2026-12-03）
- S9c は**段階 3**（`MOFE_JUDGE_LANGUAGES=both`）。旧ジャッジ（legacy/coexist）はまだ動いていて、worker は `legacy_judge = true`。
- S10（コードテスト）、TLE ノックアウト、S12 の backend と worker はデプロイ済み（2026-12-03 の時点で judge-1 は `sha-35ce0e2`。judge-2 は止まっていて、前のイメージのまま）。
- **この表は本番より遅れていることがある**。本番の状態はユーザーに確かめる。

## 次にやること
- S9c の段階 4（backend `new`、旧ジャッジを止め、worker を `legacy_judge = false` に。cutover.md）→ 上の「段階 4 の後に消すもの」。A7 の言語ごとの件数と時間の比をここに残す。
- S12: frontend（`docs/go-judge/Claude outputs/interactive-frontend-prompt.md`、別のセッション）の実装と本番、judge-2 のイメージの入れ替え（次に起動したとき）。
