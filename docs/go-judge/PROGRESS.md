# go-judge 移行の進捗
計画: https://claude.ai/artifact/EVmcFLHE92hJwVq6SuGj4t
記録（S0〜S7c のメモの全文、計画 第4版までの節）: https://claude.ai/artifact/NkX2EGyhq8SCVBUkDNiwBm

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
| S9   | 未着手   |            |                                   |
| S10  | 未着手   |            |                                   |
| S11  | 未着手   |            |                                   |
| S12  | 未着手   |            |                                   |

## 後の段階で使う情報
- go-judge は v1.14.2。sandbox イメージは `ghcr.io/mofecoder/mofe-judge-sandbox:sha-d184f42`（`:2611`。圧縮で 1.57 GB）。GCC は `mofe-toolchain-gcc:15.3.0`。
- dev-sandbox（C++ と Python だけ）: `docker compose -f compose.dev.yaml up -d --build`（5050 番、`-src-prefix=/cache`）。`cargo run -- smoke --gojudge http://localhost:5050 --lang cpp23,python`。
- 結合テスト: `docker compose -f compose.test.yaml up -d --wait` のあと `MOFE_TEST_DB_URL=mysql://root:root@127.0.0.1:3307/mofe_test MOFE_TEST_GCS_ENDPOINT=http://127.0.0.1:4443 cargo test`（今 179 件）。クエリを変えたら `cargo sqlx prepare -- --all-targets`（sqlx-cli 0.9.1）。
- e2e: `SANDBOX=dev tools/e2e.sh`（Mac、18 件）。x86_64 は e2e.yml（`SANDBOX=prod`）。最後に通った run は https://github.com/mofecoder/mofe-judge-main/actions/runs/46112691391 （a4deee5、18 件、通知 1 通、fileId 0 件、bench_ms 278）。CI ランナーの bench_ms は 180〜280 で、本番の値とは別物。
- backend の migration（feature/go-judge）: S5 `db/migrate/20261126151036_add_judge_lease_to_submissions.rb`、`20261126151037_create_judge_workers.rb`、S7b `20261128120000_add_output_capture.rb`。`tests/schema/schema.sql` は backend eb4252b の開発 DB から `tools/dump-schema.sh` で作った。`bin/rails test`（`docker compose exec -T app bundle exec rails test`）は 524 件。
- **backend と frontend の feature/go-judge は push していない。S5、S7b、S8 とも本番には未デプロイ。**
- **S8 から backend は active な言語の key だけを受け付ける**ので、backend と frontend の feature/go-judge は S9 で同時にデプロイする（S5 の先行デプロイをするなら backend の cfdee44 まで）。言語を変えたら judge で `languages.json` を作り直し、`tools/sync-languages.sh ~/develop/mofe/backend`。
- 手元の frontend の dev サーバは `.env.local`（手元の backend の 3000 番）。`.env` は本番の API を向いている。`pnpm lint` は `eslint --fix` なので、関係ないファイル（ContestSidebar.vue の disable コメント）を書き換えることがある。
- frontend の `pnpm lint` には既存の警告が 10 件ある（増えていなければよい）。`.vue` の型チェック（vue-tsc）は入っていない。
- 手元で通知を試すときの webhook と ping の URL は `~/.config/mofe-judge/notify-check.env`（リポジトリの外）。
- 手元で backend から GCS を使うときは `MOFE_GCS_ENDPOINT`（fake-gcs）を必ず付ける（無いと本番のバケットにつながる）。

## 次にやること
- S9: backend と frontend の feature/go-judge を同時にデプロイする（S8）。本番の MariaDB 10.0.19 で S5 と S7b の migration と TLS（だめなら `ssl-mode=disabled`）を確かめる。出力のバケット（`mofe-judge-output`、lifecycle 3日、IAM）の作成コマンドと `[notify]` の設定を deploy.md に、Healthchecks.io のチェックの一時停止を cutover.md に書く。本番用の Discord の webhook と Healthchecks.io のチェックはユーザーが用意する。backend / worker の `MOFE_GCS_OUTPUT_BUCKET` と frontend の `NUXT_PUBLIC_DEBUG_SUBMISSION=true` を本番に設定する。
- S12 を始める前に、D5（インタラクティブの判定の優先順位）をユーザーが決める。
