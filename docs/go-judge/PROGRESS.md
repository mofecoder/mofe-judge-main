# go-judge 移行の進捗
計画: https://claude.ai/artifact/EVmcFLHE92hJwVq6SuGj4t

| 段階 | 状態     | 完了日     | コミット                          |
|------|----------|------------|-----------------------------------|
| S0   | 完了     | 2026-11-26 | judge 6d8646b / backend 82d6b5f（master から分岐のみ） |
| S1   | 完了     | 2026-11-26 | judge 53d6d08 |
| S2   | 完了     | 2026-11-26 | judge 52a880c..a4576bc（記録はこの次のコミット） |
| S3   | 完了     | 2026-11-27 | judge 5d65922（images.yml run 45845742001） |
| S4   | 進行中   |            |                                   |
| S5   | 完了     | 2026-11-27 | backend e0b0df4, c7b8645 |
| S6   | 完了     | 2026-11-27 | judge 8fdaed5 |
| S7   | 未着手   |            |                                   |
| S8   | 未着手   |            |                                   |
| S9   | 未着手   |            |                                   |
| S10  | 未着手   |            |                                   |
| S11  | 未着手   |            |                                   |

## S0 のメモ
- wip/v4-draft: 40c36a8（サブモジュール cafecoder-docker-rs feature/improve-dockerfile: 0ae76dc）
- feature/go-judge では、サブモジュールは main が指す d6063c7 のまま。
- 設計 Artifact の写しは docs/go-judge/archive/ に置いた。

## S1 のメモ
- go-judge v1.14.2（criyle/go-judge、latest の digest sha256:f364e32903a4ed8fb8cfb7cc365a8513ac5e7edafa864c34eff94e0ff9e26874）
- Mac の項目は確認済み（docs/go-judge/gojudge-facts.md）。fixtures 12件。
- x86_64: https://github.com/mofecoder/mofe-judge-main/actions/runs/45840622348
- 詳細設計と違った項目: なし。設計を補うこととして、(1) go-judge を再起動すると fileId が消え、/run が HTTP 404 と JSON 文字列を返すので、S2 のクライアントで扱う。(2) 存在しない CPU を cpuSetLimit に渡すと Internal Error になる。(3) stackLimit の既定値は環境で違う（8 / 16 MiB）ので、必ず指定する。
- gojudge-facts.yml は既定ブランチに無いと手動トリガできないため、feature/go-judge への push（experiments/gojudge 以下の変更）でも動くようにした。

## S2 のメモ
- crate: `mofe-judge-worker`（edition 2024、rustc 1.100）。主な依存: tokio 1.54、reqwest 0.13（rustls）、sqlx 0.9.1（Rust 1.100 に更新後に 0.8.6 から上げた。rust-version 1.94）。sqlx は S6、ulid は S7 まで未使用で、Cargo.toml の [lints.cargo] で unused_dependencies を許可している（S7 で外す）。
- サブコマンド: `languages check <path>`、`languages export-json [<path>]`、`smoke --gojudge <URL> (--lang a,b | --all) [--available-only] [--cpu 0]`。
- dev-sandbox: イメージ `mofe-judge-dev-sandbox:local`（images/dev-sandbox、criyle/go-judge:v1.14.2 + apt の g++ / python3、ac-library v1.5.1、testlib 0.9.41）。起動は `docker compose -f compose.dev.yaml up -d --build`、5050 番、`-src-prefix=/cache`。linux/amd64・arm64 とも buildx でビルドできた。
- smoke（Mac）: cpp23 / python の hello、stdin、recursion（10^6 段）、threads（4スレッド、cpuSetLimit "0"）がすべて OK。Python の再帰は setrecursionlimit だけで 10^6 段通った（深さの調整は不要）。
- 公式の mount.yaml は /opt を見せない → Dockerfile で bind を足した（decisions.md の「変更」）。
- テスト 36 件（fixtures 12 件のデシリアライズ、wiremock、リクエストのスナップショット、languages の検証ルール、config）。worker.yml はまだ Actions で動かしていない（push していない）。
- サブモジュール cafecoder-docker-rs は残してある（S7 で scoring.rs を移植、S11 で外す）。scripts/ と test_db/ も残している。

## S3 のメモ
- Mac: `languages check` OK（5 言語）、dev-sandbox（gfortran を追加）で smoke c17 / cpp20 / cpp23 / fortran / python がすべて OK。
- x86_64（images.yml）: https://github.com/mofecoder/mofe-judge-main/actions/runs/45845742001 （5d65922、success）
  - `ghcr.io/mofecoder/mofe-toolchain-gcc:15.3.0` sha256:870dd8a219df5d98a44440cfacf2b5a3f94d173509e38cbbcdfd58cad33633a1（gcc ジョブ 20分40秒）
  - `ghcr.io/mofecoder/mofe-judge-sandbox:2611`、`:sha-5d65922` sha256:2c8874c42b38206368d188b2ebc131b2ea4e3279f82c104b6408ee8143473425（sandbox ジョブ 1分18秒）
  - smoke（c17 / cpp20 / cpp23 / fortran × hello / stdin / recursion / threads）16 件すべて OK（1分22秒）。全体 23分36秒。

## S4 のメモ
- 版は decisions.md（2026-11-27、S4）の表のとおり。active 19 言語、旧言語 45 件（active = false）。
- 手元（Mac の linux/amd64 エミュレーション、`-no-seccomp`）: 言語ごとの stage と全体のビルドが通り、smoke --all の 19 言語 × 4 ケースがすべて OK。展開後のイメージは 4.33 GB。時間の値はエミュレーションなので使わない。
- PyPy の numpy は外した。PyPy の再帰は 5×10^5 段、Raku の再帰は 10^5 段、Bash の再帰は 10^3 段に下げた（decisions.md）。
- Kotlin 2.4.21 と JDK 27: kotlinc は警告なしでコンパイルでき、`java -jar` で動く。
- x86_64（images.yml）1回目: https://github.com/mofecoder/mofe-judge-main/actions/runs/45863501961 （95861d4）。sandbox のビルドは成功、smoke は 76 件中 64 件 OK、12 件 NG。worker.yml（初めての結合テスト）は成功。
  - NG は手元（`-no-seccomp`）では通っていたもので、go-judge の seccomp が原因と見ている（未確認）:
    - java: コンパイルで `java.io.IOException: Operation not permitted`（javac か jar）。
    - csharp: コンパイルが wall 30 秒で TLE（CPU は約 2.5 秒。何かを待って止まっている）。
    - crystal: コンパイルで `pthread_kill failed at suspend: errcode= 1`（Boehm GC のスレッド停止のシグナル）。
  - 対応: go-judge の既定の seccomp に、Docker の既定では許可されている syscall を足した seccomp.yaml を使う（decisions.md）。smoke が落ちたときは、止めずに記録する版で動かし直して止められた syscall を Summary に出す。
  - images.yml の paths-filter が main と比べていて毎回 gcc ジョブが動くので、`base: ${{ github.ref_name }}` にした（未 push）。

## S5 のメモ
- migration（backend feature/go-judge）: `db/migrate/20261126151036_add_judge_lease_to_submissions.rb`、`db/migrate/20261126151037_create_judge_workers.rb`（タイムスタンプは UTC）。S6 の tests/schema/schema.sql は c7b8645 以降の backend で作る。
- submissions: judge_token（varchar 26、unique）、judge_worker（varchar 64）、lease_until（datetime(6)）、judge_attempts（tinyint、既定 0）。index は [status, updated_at]、judge_token（unique）、lease_until。
- judge_workers: 主キーは id（varchar 64）。`create_table id: { type: :string, limit: 64 }` で作ったので、utf8mb4 になる（既存テーブルの多くは utf8mb3）。timestamps は無し（詳細設計どおり）。
- リジャッジ（api/contests_controller.rb）: status などに加えて judge_token / lease_until を NULL、judge_attempts を 0 に戻す。judge_worker は残す。
- 順位表（api/standings_controller.rb）: 判定中の条件を private の `judging?`（judge_token がある、または WJ WR CP WIP）にまとめ、2か所で使う。select に judge_token を足した。first_ac（最初の AC）は今も status == 'AC' だけを見る（解放と最終結果が同じ UPDATE なので、トークン付きの AC は無い前提）。
- 確認（Mac）: db:migrate → db:rollback STEP=2 → db:migrate で schema.rb が同じに戻る。rails test 498 件すべて成功（追加 5 件）。
- 本番への先行デプロイ: していない（するかと時期はユーザーが決める）。

## S6 のメモ
- tests/schema/schema.sql は backend c7b8645（S5 の migrate 済み）の開発 DB から tools/dump-schema.sh で作った（23 テーブル。ar_internal_metadata と schema_migrations も含む）。
- src/db: `Db::acquire`（回収 → 通常、両方0行ならもう1回）→ `AcquireOutcome::{Acquired(Job), GaveUp, Empty}`。`extend` / `set_status` / `release` / `abandon` / `insert_testcase_result` は0行なら `DbError::LostLease`。`problem` / `testcases` は S7 の準備用。sqlx は `found_rows(true)`（同じ値の UPDATE も1行と数える）。
- src/storage: `Gcs`（list / get）、`Cache`（`tc/<uuid>/<name>.<gen>.in|out`、`checker/<sha256>`、rename での書き込み、mtime の LRU、uuid ごとのロック）、`sync_testcases`、`checker_key`。
- .sqlx/ は `cargo sqlx prepare -- --all-targets`（sqlx-cli 0.9.1）で作った。worker.yml は `SQLX_OFFLINE: true`。クエリを変えたら compose.test.yaml を起動して作り直す。
- 結合テスト: `docker compose -f compose.test.yaml up -d --wait` のあと `MOFE_TEST_DB_URL=mysql://root:root@127.0.0.1:3307/mofe_test MOFE_TEST_GCS_ENDPOINT=http://127.0.0.1:4443 cargo test`。DB 11 件（tests/db_lease.rs）、fake-gcs 3 件（tests/storage_gcs.rs）、wiremock の再試行 4 件（tests/storage_retry.rs）。環境変数が無ければ skip する。テストごとに `mofe_t_<ulid>` を作って消す（失敗したテストの DB は残る）。
- worker.yml に integration ジョブ（compose.test.yaml を起動）を足した。まだ Actions で動かしていない（push していない）。
- [lints.cargo] の unused_dependencies の許可を外した。
- checker の既定パスは `checker_sources/wcmp.cpp`（decisions.md）。
- S7 への申し送り: evict は使用中のファイルも消しうる。判定中の問題は evict の対象から外すか、判定の合間に呼ぶこと。

## 次にやること
- S7: 判定パイプライン（src/db と src/storage を使う）。
