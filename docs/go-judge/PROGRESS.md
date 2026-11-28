# go-judge 移行の進捗
計画: https://claude.ai/artifact/EVmcFLHE92hJwVq6SuGj4t
記録（S0〜S7c のメモの全文、計画 第4版までの節）: https://claude.ai/artifact/NkX2EGyhq8SCVBUkDNiwBm
インフラ要件（新しいジャッジサーバ。別のチャットで議論する用）: https://claude.ai/artifact/Wk9CUXGsXHbJXbALyYfnnW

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
| S9b  | 未着手   |            |                                   |
| S9c  | 未着手   |            |                                   |
| S10  | 未着手   |            |                                   |
| S11  | 未着手   |            |                                   |
| S12  | 未着手   |            |                                   |

## 後の段階で使う情報
- go-judge は v1.14.2。sandbox イメージは `ghcr.io/mofecoder/mofe-judge-sandbox:sha-d184f42`（`:2611`。圧縮で 1.57 GB）。GCC は `mofe-toolchain-gcc:15.3.0`。
- dev-sandbox（C++ と Python だけ）: `docker compose -f compose.dev.yaml up -d --build`（5050 番、`-src-prefix=/cache`）。`cargo run -- smoke --gojudge http://localhost:5050 --lang cpp23,python`。
- 結合テスト: `docker compose -f compose.test.yaml up -d --wait` のあと `MOFE_TEST_DB_URL=mysql://root:root@127.0.0.1:3307/mofe_test MOFE_TEST_GCS_ENDPOINT=http://127.0.0.1:4443 cargo test`（今 184 件）。クエリを変えたら `cargo sqlx prepare -- --all-targets`（sqlx-cli 0.9.1）。
- e2e: `SANDBOX=dev tools/e2e.sh`（Mac、18 件）。x86_64 は e2e.yml（`SANDBOX=prod`）。最後に通った run は https://github.com/mofecoder/mofe-judge-main/actions/runs/46112691391 （a4deee5、18 件、通知 1 通、fileId 0 件、bench_ms 278）。CI ランナーの bench_ms は 180〜280 で、本番の値とは別物。
- backend の migration（feature/go-judge）: S5 `db/migrate/20261126151036_add_judge_lease_to_submissions.rb`、`20261126151037_create_judge_workers.rb`、S7b `20261128120000_add_output_capture.rb`。`tests/schema/schema.sql` は backend eb4252b の開発 DB から `tools/dump-schema.sh` で作った。`bin/rails test`（`docker compose exec -T app bundle exec rails test`）は 543 件。
- **backend 51ce958、frontend cfd0eca、judge legacy/coexist e45cc7b を push 済み（マージはしていない）。S5、S7b、S8、S8b とも本番には未デプロイ。**
- backend は active な項目の key だけを受け付ける（S8）が、`MOFE_JUDGE_LANGUAGES=old`（既定）なら旧 innerName が旧ジャッジの項目の key なので、今の本番の frontend とも組める（S8b）。言語を変えたら judge で `languages.json` を作り直し、`tools/sync-languages.sh ~/develop/mofe/backend`。並行運用中は languages.toml の alias を変えない（`legacy_langs_match_legacy_judge` が落ちる）。
- 旧ジャッジ（legacy/coexist）のビルド: sqlx 0.7.1 は `SQLX_OFFLINE` で使える `.sqlx/` が無いので、今までどおり `DATABASE_URL` のある環境で `cargo build --release`（x86_64、ユーザーが行う）。Mac の確認は `DATABASE_URL=mysql://root:root@127.0.0.1:3307/mofe_test cargo check`（rustc 1.100.0。submodule の cafecoder-docker-rs が要る）。
- **S9 の切り替えの順番（S8b、S9a。S9b で cutover.md に書く。本番の操作はすべてユーザーの確認を取る）**:
  1. 前提: S5、S7b の migration。backend と frontend の feature/go-judge を `MOFE_JUDGE_LANGUAGES=old` でデプロイする。旧ジャッジを legacy/coexist のバイナリに入れ替える。ここまでは利用者から見て今と同じ。
  2. 新サーバ: 新しい worker を `legacy_judge = true`（`MOFE_WORKER_LEGACY_JUDGE=true`）、`MOFE_DB_WORKER_ID=judge-1`（2台目は `judge-2`。S9a）で起動し、shadow 比較をする（差分は「判定環境・言語の版（A7）・それ以外」に分ける。decisions.md の「shadow の差分の分け方」）。
  3. 並行運用の開始: backend を `both` にし、frontend を `NUXT_PUBLIC_DEBUG_SUBMISSION=true` にする。新しい言語が出て、新しい worker が判定し始める。
  4. 並行運用の終わり: backend を `new` にする。旧ジャッジの言語の WJ / WR が 0 件になったら、取り残しの CP / WIP（`judge_token IS NULL` で `updated_at` が `UTC_TIMESTAMP(6)` の 1 時間より前。legacy/coexist が CP / WIP / IE で updated_at を書く。decisions.md の「旧ジャッジが取り残した CP / WIP」）を数え、旧ジャッジが動いているうちに `status = 'WR'` に戻す。「旧ジャッジの言語の WJ / WR が 0 件、かつ `judge_token IS NULL` の CP / WIP が 0 件」になったら旧ジャッジを止める。worker を `legacy_judge = false` にして再起動する（以後、旧 innerName の提出のリジャッジも新しい worker が新しいコンパイラで判定する。S8 の決定。影響の大きさは shadow の A7 の件数）。
  - ロールバック（3 の後）: backend を `old` に戻す（新しい言語が一覧から消える）。新しい言語の判定待ちは、新しい worker を止めると WJ のまま残る。旧ジャッジでは判定できないので、直してから新しい worker で判定するか、IE にする。
  - ロールバック（4 の後）: 新しい worker を止める → decisions.md の「ロールバックで旧ジャッジに渡す提出」の SQL（`status = 'WR'`。判定中だった行と、abandon で途中の結果を残したまま WJ に戻った行。旧ジャッジは WR のときだけ `testcase_results` を消すので、手で消す手順は無い）→ 旧ジャッジを起動 → worker を `legacy_judge = true` で起動 → backend を `old` か `both` にする。
  - 順番の注意: 3 より前に、必ず 1 の旧ジャッジの入れ替えと 2 の `legacy_judge = true` を済ませる。旧ジャッジが古いままだと新しい言語の提出を取って IE にする。新しい worker が `legacy_judge = false` だと旧ジャッジの言語の提出を新しいコンパイラで判定する。
- 手元の frontend の dev サーバは `.env.local`（手元の backend の 3000 番）。`.env` は本番の API を向いている。`pnpm lint` は `eslint --fix` なので、関係ないファイル（ContestSidebar.vue の disable コメント）を書き換えることがある。
- frontend の `pnpm lint` には既存の警告が 10 件ある（増えていなければよい）。`.vue` の型チェック（vue-tsc）は入っていない。
- 手元で通知を試すときの webhook と ping の URL は `~/.config/mofe-judge/notify-check.env`（リポジトリの外）。
- 手元で backend から GCS を使うときは `MOFE_GCS_ENDPOINT`（fake-gcs）を必ず付ける（無いと本番のバケットにつながる）。

## 次にやること
- 計画の第7版で S9 を3つに分けた（S8b の後のレビュー、2026-11-28）。S9a と S9b は本番に入らずに進められる。
- S9a: レビューの指摘を decisions.md と PROGRESS.md に反映する。① shadow の基準に A7「言語の版の変化」を足し、差分を「判定環境・言語の版・それ以外」に分ける ② 旧ジャッジが取り残した CP / WIP（judge_token なし）を段階 4 の前に数えて WR に戻す ③ ロールバックの SQL を `status = 'WR'` にする（旧ジャッジは WR のときだけ testcase_results を消す） ④ 本番は `MOFE_DB_WORKER_ID` をサーバごとに固定 ⑤ バックアップの push と、S8b のコミットでの e2e.yml（ユーザーの許可を取る）。
- S9b: shadow サブコマンドと tools/shadow-report、worker のイメージを ghcr に push するワークフロー、deploy/compose.yaml、deploy.md、cutover.md。
- S9c（本番）: 本番の MariaDB 10.0.19 で S5 と S7b の migration と TLS（だめなら `ssl-mode=disabled`）を確かめる。出力のバケット、Discord の webhook、Healthchecks.io のチェックはユーザーが用意する。上の「S9 の切り替えの順番」で段階 1〜4 を進める（backend と frontend は old で先にデプロイできる）。
- S12 を始める前に、D5（インタラクティブの判定の優先順位）をユーザーが決める。
