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
| S9b  | 完了     | 2026-11-29 | judge ebdfb9b..3a6549d（e2e.yml run 46166851064、worker.yml run 46166851083。イメージ `mofe-judge-worker:sha-3a6549d`） |
| S9c  | 未着手   |            |                                   |
| S10  | 未着手   |            |                                   |
| S11  | 未着手   |            |                                   |
| S12  | 未着手   |            |                                   |

## 後の段階で使う情報
- go-judge は v1.14.2。sandbox イメージは `ghcr.io/mofecoder/mofe-judge-sandbox:sha-d184f42`（`:2611`。圧縮で 1.57 GB）。GCC は `mofe-toolchain-gcc:15.3.0`。
- dev-sandbox（C++ と Python だけ）: `docker compose -f compose.dev.yaml up -d --build`（5050 番、`-src-prefix=/cache`）。`cargo run -- smoke --gojudge http://localhost:5050 --lang cpp23,python`。
- 結合テスト: `docker compose -f compose.test.yaml up -d --wait` のあと `MOFE_TEST_DB_URL=mysql://root:root@127.0.0.1:3307/mofe_test MOFE_TEST_GCS_ENDPOINT=http://127.0.0.1:4443 cargo test`（今 201 件）。クエリを変えたら `cargo sqlx prepare -- --all-targets`（sqlx-cli 0.9.1）。
- e2e: `SANDBOX=dev SHADOW=1 tools/e2e.sh`（Mac、18 件 ＋ shadow。`SHADOW=1` で verify の後に shadow → shadow-report を流し、「それ以外」0 件と DB が変わらないことを確かめる）。x86_64 は e2e.yml（`SANDBOX=prod`）。最後に通った run は https://github.com/mofecoder/mofe-judge-main/actions/runs/46166851064 （3a6549d、18 件、通知 1 通、fileId 0 件、bench_ms 277、shadow は判定 17 件・比べない 1 件（IE）・「それ以外」0 件で DB は変わらない）。CI ランナーの bench_ms は 180〜280 で、本番の値とは別物。
- backend の migration（feature/go-judge）: S5 `db/migrate/20261126151036_add_judge_lease_to_submissions.rb`、`20261126151037_create_judge_workers.rb`、S7b `20261128120000_add_output_capture.rb`。`tests/schema/schema.sql` は backend eb4252b の開発 DB から `tools/dump-schema.sh` で作った。`bin/rails test`（`docker compose exec -T app bundle exec rails test`）は 543 件。
- **backend 51ce958、frontend cfd0eca、judge legacy/coexist e45cc7b を push 済み（マージはしていない）。S5、S7b、S8、S8b とも本番には未デプロイ。**
- backend は active な項目の key だけを受け付ける（S8）が、`MOFE_JUDGE_LANGUAGES=old`（既定）なら旧 innerName が旧ジャッジの項目の key なので、今の本番の frontend とも組める（S8b）。言語を変えたら judge で `languages.json` を作り直し、`tools/sync-languages.sh ~/develop/mofe/backend`。並行運用中は languages.toml の alias を変えない（`legacy_langs_match_legacy_judge` が落ちる）。
- 旧ジャッジ（legacy/coexist）のビルド: sqlx 0.7.1 は `SQLX_OFFLINE` で使える `.sqlx/` が無いので、今までどおり `DATABASE_URL` のある環境で `cargo build --release`（x86_64、ユーザーが行う）。Mac の確認は `DATABASE_URL=mysql://root:root@127.0.0.1:3307/mofe_test cargo check`（rustc 1.100.0。submodule の cafecoder-docker-rs が要る）。
- **S9 の切り替えの順番は [cutover.md](cutover.md)**（本番の操作はすべてユーザーの確認を取る）。要点: 段階 1 で migration、backend と frontend（`old`）、旧ジャッジを legacy/coexist に → 段階 2 で新しい worker（`legacy_judge = true`、`judge-1`）と shadow 比較（「それ以外」0 件まで） → 段階 3 で backend `both`、frontend のデバッグ提出 → 段階 4 で backend `new`、旧ジャッジの言語の WJ / WR と取り残しの CP / WIP が 0 件になったら旧ジャッジを止め、worker を `legacy_judge = false` に。3 より前に、必ず旧ジャッジの入れ替えと `legacy_judge = true` を済ませる。ロールバックの SQL は `status = 'WR'`（cutover.md）。
- サーバの準備とデプロイは [deploy.md](deploy.md)（`deploy/compose.yaml`、`/etc/mofe-judge` の秘密のファイル、出力のバケット、通知、読み取り専用の DB ユーザー、旧ジャッジの入れ替え）。
- **shadow 比較**（S9b）: `mofe-judge-worker shadow --from <id> --to <id> [--out <file>]`（DB には書かない。読み取り専用のユーザーで動かす。`--out` は追記、Ctrl-C で止めるとログに再開の `--from`）→ `mofe-judge-worker shadow-report <jsonl>... --accept docs/go-judge/shadow-accepted.toml`（Markdown。「それ以外」が 1 件以上なら終了コード 1）。サーバでは `docker compose run --rm -T shadow shadow …`（cutover.md の段階 2）。JSONL の形は `src/shadow/mod.rs` の `ShadowLine`、分け方は decisions.md の「shadow の差分の分け方」。
- 旧ジャッジの言語の一覧: `cargo run -- languages legacy-langs --sql`（19 個。cutover.md の SQL に貼る）。
- worker のイメージ: `ghcr.io/mofecoder/mofe-judge-worker:sha-<7桁>`（worker.yml の `image` job。push のたび）。最初のイメージは `ghcr.io/mofecoder/mofe-judge-worker:sha-3a6549d`（digest `sha256:4fdad825104ac30fdccbcc66d5cc41e8bf278c3c5244dcd91a8d45e9c597de62`、https://github.com/mofecoder/mofe-judge-main/actions/runs/46166851083 ）。
- 手元の frontend の dev サーバは `.env.local`（手元の backend の 3000 番）。`.env` は本番の API を向いている。`pnpm lint` は `eslint --fix` なので、関係ないファイル（ContestSidebar.vue の disable コメント）を書き換えることがある。
- frontend の `pnpm lint` には既存の警告が 10 件ある（増えていなければよい）。`.vue` の型チェック（vue-tsc）は入っていない。
- 手元で通知を試すときの webhook と ping の URL は `~/.config/mofe-judge/notify-check.env`（リポジトリの外）。
- 手元で backend から GCS を使うときは `MOFE_GCS_ENDPOINT`（fake-gcs）を必ず付ける（無いと本番のバケットにつながる）。

## 次にやること
- S9c（本番。すべてユーザーの確認を取る）: [cutover.md](cutover.md) の段階 1〜4 を進める。ユーザーが用意するもの: 新しいサーバ（インフラ要件の Artifact、別のチャットで決める）、出力のバケット、Discord の webhook、Healthchecks.io のチェック、読み取り専用の DB ユーザー（deploy.md）。最初に本番の MariaDB 10.0.19 で S5 と S7b の migration と TLS（だめなら `ssl-mode=disabled`）を確かめる。shadow 比較の「それ以外」が 0 件になったら段階 3 に進む。A7 の言語ごとの件数と時間の比をここに残す。
- S12 を始める前に、D5（インタラクティブの判定の優先順位）をユーザーが決める。
