# go-judge 移行の進捗
計画: https://claude.ai/artifact/EVmcFLHE92hJwVq6SuGj4t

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
| S8   | 未着手   |            |                                   |
| S9   | 未着手   |            |                                   |
| S10  | 未着手   |            |                                   |
| S11  | 未着手   |            |                                   |
| S12  | 未着手   |            |                                   |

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
- x86_64（images.yml）: https://github.com/mofecoder/mofe-judge-main/actions/runs/45946334781 （d184f42、success）
  - `ghcr.io/mofecoder/mofe-judge-sandbox:2611`、`:sha-d184f42` sha256:89b78d0d5e0e2a9277a6e9cac4479eb38f30815276295e7df86266cf0f44c581。サイズは圧縮で 1.57 GB、展開後 4.33 GB（手元で同じ Dockerfile をビルドした値）。
  - sandbox ジョブ 2分25秒（キャッシュあり）、smoke ジョブ 5分39秒。gcc ジョブは paths-filter の修正で skip。
  - smoke --all（`--cpu 1`）: 19 言語 × 4 ケース = 76 件すべて OK。
- 1回目（95861d4、run 45863501961）は Java、C#、Crystal のコンパイルが go-judge の既定の seccomp で落ちた。Docker の既定で許可されている syscall を足した seccomp.yaml で直した（decisions.md）。
- Hello World の time と runTime の差（x86_64）: どの言語も 2 ms 未満で、50 ms を超える言語は無い。Hello World の time そのもの（起動の重さ）は、Raku 144 ms、Kotlin 60 ms、Ruby 49 ms、Java 32 ms、PyPy 25 ms、C# 21 ms、Python 11 ms、ほかは 3 ms 以下。
- JVM / .NET の1コアの所見: smoke の threads（4スレッドで各 10^7 回の加算）は Java 90 ms、Kotlin 87 ms、C# 36 ms で、1コアでも問題なく終わる。10^6 段の再帰は Java 78 ms、Kotlin 128 ms、C# 40 ms。コンパイルも1コア（30 秒の上限）で通った（コンパイル時間は smoke では出していない。S7 で測る）。
- 遅めのもの: Raku の threads 1.2 秒、Bash の threads 1.1 秒（4サブシェルで各 10^5 回）、dc の再帰 0.6 秒、PyPy の再帰（5×10^5 段）0.59 秒、Perl の再帰 0.52 秒。いずれも smoke の TL 2 秒に収まる。
- PyPy の numpy は外した。PyPy の再帰は 5×10^5 段、Raku は 10^5 段、Bash は 10^3 段に下げた（decisions.md）。
- Kotlin 2.4.21 と JDK 27: kotlinc は警告なしでコンパイルでき、`java -jar` で動く。
- 手元（Mac の linux/amd64 エミュレーション）では go-judge が seccomp を入れられないので、`-no-seccomp` で起動して確かめた。seccomp に関わる問題は手元では見つからない。
- dev-sandbox（images/dev-sandbox）は S3 のまま（C++、Python のみ）。全言語を手元で試すときは、本番の sandbox イメージを amd64 エミュレーションで使う。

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

## S7 のメモ
- 設計の更新（ユーザーの要望: 判定方式とジョブの種類を足せる形にする）: 詳細設計 第3版（②-8 判定方式とジョブの種類、要決定 D5）、作業計画 第3版（S7 の書き換え、S10 への追記、**S12 インタラクティブ問題**を追加。前提 S9）、再設計方針 版6（S12 への参照を1行）。decisions.md の S7 の項目。
- インタラクティブの実機確認（Mac）: pipeMapping の書式、結果は cmd の順、提出が TLE だと interactor は EOF で WA（`interactive_pipe_{accepted,tle,re}.json`）。このため D5 の推奨を計画の案から変えた（**S12 の前にユーザーが決める**）。
- 構成: `src/judge/{status,testlib,scoring,program,runner,job,pipeline}.rs`、`src/judge/method/{mod,batch}.rs`、`src/slot.rs`、`src/worker.rs`、`src/db/worker.rs`、`src/bench.cpp`。`run` サブコマンド。languages.toml に `[testlib]`。
- 計画から変えたこと（decisions.md）: lease を失ったときは `select!` で打ち切らず、`/run` の前で止める協調的な中断にした（fileId を残さないため）。testcase の score が TLE などで 0 なので、Min の集計は旧ジャッジと結果が変わりうる。
- テスト: 単体と結合で 124 件（db_judge 5 件、judge_runner 7 件、judge_pipeline 3 件などを追加）。worker.yml の integration に db_judge を足した。
- e2e（Mac、`SANDBOX=dev tools/e2e.sh`）: 12 件すべて期待どおり。go-judge に残った fileId 0 件。

  | ケース | 言語 | 期待（status point 件数） | 結果 |
  |---|---|---|---|
  | rejudge（判定中にリジャッジ） | python | AC 100 3 | OK |
  | ac_cpp | cpp23 | AC 100 3 | OK |
  | ac_python | python | AC 100 3 | OK |
  | wa | cpp23 | WA 0 3 | OK |
  | tle_busy | cpp23 | TLE 0 3 | OK |
  | tle_sleep | cpp23 | TLE 0 3 | OK |
  | mle | cpp23 | MLE 0 3 | OK |
  | re | cpp23 | RE 0 3 | OK |
  | ce | cpp23 | CE 0 0 | OK |
  | ole（70 MiB） | cpp23 | OLE 0 3 | OK |
  | partial（Score 30 × 2、Sum） | cpp23 | WA 60 2 | OK |
  | partial_full | cpp23 | AC 200 2 | OK |
- 1回目の e2e では mle が WA だった（GCC が malloc と memset を最適化で消していた。テストのソースを volatile で触る形に直した。worker の問題ではない）。
- Mac の bench_ms は 252〜280（判断には使わない）。
- x86_64（Actions、`SANDBOX=prod`、`mofe-judge-sandbox:sha-d184f42`、AMD EPYC 7763、2 slot）: https://github.com/mofecoder/mofe-judge-main/actions/runs/45963364584 （8b86b49、success）。12 件すべて期待どおり、go-judge に残った fileId 0 件。
  - 時間（ms）: ac_cpp 1、ac_python 12、rejudge（sleep 0.6 秒）613、tle_busy 1301（cpuLimit = TL + 200 ms で go-judge が打ち切る）、tle_sleep 2001（clockLimit = TL + 1 s）、mle 539（1,024,016 KB で MLE）、re 111、ole 38。TL（1000 ms）の近くで AC になるケースは無く、TLE の検出は cpuLimit / clockLimit どおり。境目ぎりぎりの判定は S9 の shadow 比較で見る。
  - **CI ランナーでの bench_ms: 275**（本番の値とは別物）。Mac は 252〜280。
- 同じ push で worker.yml（integration に db_judge を追加）run 45963364555、gojudge-facts.yml run 45963364559、images.yml run 45963364366（languages.toml の変更で sandbox を作り直し、smoke --all も success。gcc は skip）がすべて success。
- Artifact の版: 詳細設計 第3版（version 3）、作業計画 第3版（version 6。S7 完了を反映）、再設計方針 version 6。

## S7 の後のレビュー修正（2026-11-27〜28）
S0〜S7 をレビューして見つけたものを、S8 の前に直した（push はまだ）。決めたことは decisions.md の「S7 の後のレビュー」の項目。

| | 直したこと | コミット |
|---|---|---|
| 3 | コンパイルの cpuLimit を `30 s × 使うコアの数` に（compile_cores = 2 の Kotlin、C#、Rust が wall 約 15 s で CE になっていた） | 1507570 |
| 4 | 確保の UPDATE を回収 → WJ → WR に分け、index `[status, updated_at]` を使うように。1213 / 1205 と確保直後の LostLease はやり直す。IE にする UPDATE に `deleted_at IS NULL` | 9c35c22 |
| 1・2 | collector の上限を超えても CE・OLE にしない（コンパイルの警告が 64 KiB 超、実行の stderr が 4 KiB 超）。コンパイルの stdout / stderr と実行の stderr を `pipe: true` に | c2597be |
| 6 | Config の Debug で auth_token と DB のパスワードを `***` に | 254cdce |
| 6 | テストケースの古い generation は sync では消さず、evict（書き込みロック）で消す | 3557d83 |
| 6 | worker.yml の integration に `cargo sqlx prepare --check -- --all-targets`（sqlx-cli 0.9.1） | 406cbb2 |
| 5 | テスト DB を本番に合わせて MariaDB 10.0（10.0.38）に。schema の utf8mb4 のテーブルは ROW_FORMAT=DYNAMIC、`.sqlx/` を作り直した | 63d2e6f |

- 実験（Mac、`experiments/gojudge/run.sh` の 2b。5050 番を dev-sandbox が使っていたので `GOJUDGE_PORT=5060`）: collector の `max` を超えてもプロセスは最後まで動き、出力は `max` + 1 バイトで切れる。OLE になるのは終了コード 0 のときだけで、成果物の fileId は返る。`pipe` の無い collector はサンドボックスの中のファイルに書かれ、書いた量が memory に数えられ、約 128 MiB で書けなくなる。`pipe: true` なら超えたぶんを捨てる（stderr に 300 MiB 書いても memory 約 0.7 MB）。fixture を 5 件足した（計 20 件）。gojudge-facts.md に表の行を足した。
- 4 のテスト: `concurrent_workers_get_distinct_jobs` を WJ / WR 60 件 × 24 worker に増やした。`taking_wj_does_not_wait_for_locked_wr`（WR の行を別のトランザクションがロックしていても WJ を取れる）は、直す前のコードでは 10 秒のタイムアウトで失敗し、直した後は通る。並行のテストは直す前のコードでも通った（1つの UPDATE はすぐ終わるので、ロック待ちがすぐ解ける）。
- 本番の DB は **MariaDB 10.0.19**（`10.0.19-MariaDB-log`）。10.0.19 のイメージは今の Docker で pull できない（manifest v1）。10.0.38 で、db_lease 12 件、db_judge 5 件、storage_gcs、e2e が通った。
- 確認（Mac、MariaDB 10.0.38）: `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（DB と fake-gcs ありで 133 件）、`cargo sqlx prepare --check -- --all-targets`、`SANDBOX=dev tools/e2e.sh` は 14 件すべて期待どおり（足した ac_many_warnings、ac_stderr_1m を含む。go-judge に残った fileId 0 件、bench_ms 261）。MariaDB 11.8 のときの e2e（1・2 の後）も 14 件 OK だった。
- x86_64（Actions、620286d まで push）: すべて success。
  - e2e.yml（`SANDBOX=prod`、`mofe-judge-sandbox:sha-d184f42`、AMD EPYC 7763、MariaDB 10.0）: https://github.com/mofecoder/mofe-judge-main/actions/runs/46040805810 。14 件すべて期待どおり（ac_many_warnings、ac_stderr_1m を含む。ac_stderr_1m のメモリは 568 KB）、go-judge に残った fileId 0 件、bench_ms 276。
  - worker.yml: https://github.com/mofecoder/mofe-judge-main/actions/runs/46040805920 。integration は mariadb:10.0 で db_lease 12 件、db_judge 5 件、storage_gcs 3 件、`cargo sqlx prepare --check -- --all-targets` が通った。
  - images.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46040806018 （sandbox と smoke が success、gcc は skip）、gojudge-facts.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46040806072 。

## S7b と S7c を足した経緯（2026-11-28）
- ユーザーの要望で、S8 の前に2つの段階を足した（作業計画 第4版、詳細設計 第4版、decisions.md の S7b と S7c の項目）。S8〜S12 の番号は変えない。
- **S7b デバッグ提出**: writer など（`Api::ProblemPolicy#admin_or_writer?`）が提出するとき、テストケースごとに提出の stdout / stderr と checker の stdout / stderr を専用の GCS バケットに保存し、3日で消す。将来「提出の stdout / stderr だけを一般のユーザーにも見せる」機能を足せるよう、何を保存するかは提出の列 `output_capture` で決める。
  - ユーザーの回答: 対象者は admin_or_writer? と同じ（tester を含む）。保存の上限はストリーム1つにつき 1 MiB（worker.toml で変えられる。超えたら先頭だけ保存し「途中まで」と出す）。段階名は S7b。
  - 実行の stderr の上限: 計画を立てた時点では「4 KiB を超えると OLE になるので、全提出で 64 MiB に上げる（A7）」としていたが、S7 の後のレビュー（`pipe: true`）で OLE は直っていた。ユーザーに聞き直し、**通常の提出は 4 KiB のまま、`user_stderr` を保存する提出だけ collector の max を 1 MiB にする**ことにした（A7 は足さない）。e2e の `stderr_5k` は `ac_stderr_1m` と同じことを確かめるだけなので、デバッグ提出で stderr が途中で切れるケース `debug_stderr_big` に替えた。
- **S7c 通知**: 提出が IE になったときと判定待ちの詰まりを worker から Discord の webhook に直接送る。worker が落ちた・固まったことは Healthchecks.io に ping を送って検知する（ping が途切れたら Healthchecks.io が Discord に知らせる）。
  - ユーザーの回答: 通知先は Discord（webhook に直接。外部のライブラリやサービスは使わない）、停止の検知は Healthchecks.io、通知する出来事は IE と判定待ちの詰まりだけ（起動・停止とやり直しは通知しない）。Sentry、backend の定期処理、Uptime Kuma などと比べた表は decisions.md。
  - S7c の手元の確認には、テスト用の Discord のチャンネルと webhook（ユーザーが用意）を使う。本番用は S9 で用意する。

## S7b のメモ
- go-judge の実機確認（Mac、`experiments/gojudge/run.sh` の 2c）: stderr の collector（`pipe: true`）の max を 1 MiB にして 2 MiB 書くと、受け取るのは max + 1 バイトで `CollectSizeExceeded`。TLE、RE（終了コードとシグナル）、MLE、OLE のどれでも stdout の fileId と stderr が返る。`GET /file` には Content-Length が付く（OLE のときは max + 1 なので `size` は null にする）。UTF-8 でないバイトは copyOut（JSON）では U+FFFD、`GET /file` ではバイトのまま。fixture を 6 件足した（計 26 件）。
- backend の migration: `db/migrate/20261128120000_add_output_capture.rb`（eb4252b）。**`testcase_results.outputs` は json ではなく text**（本番の MariaDB 10.0 に json 型が無い。decisions.md）。`tests/schema/schema.sql` は eb4252b の開発 DB から作り直した。
- worker: `src/judge/capture.rs`（Capture、Captured、outputs の JSON）、`Client::get_file_head`、`Gcs::upload`（scope は read_write）、`src/storage/outputs.rs`（OutputStore）、`[gcs] output_bucket`、`[output] max_bytes`。Reporter の `testcase` に出力を渡し、保存してから同じトランザクションで INSERT。`insert_testcase_result` の引数は `NewTestcaseResult` にまとめた。outputs の error に `capture`（取り出せなかった）を足した。
- テスト（Mac、MariaDB 10.0.38 と fake-gcs あり）: 147 件すべて成功（追加は capture の単体 6 件、get_file_head、upload の再試行、fake-gcs の upload、db_judge の output_capture と outputs の保存・ロールバック、judge_pipeline の all と NULL）。`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`SQLX_OFFLINE=true cargo build`、`cargo sqlx prepare --check -- --all-targets` も通る。
- e2e（Mac、`SANDBOX=dev tools/e2e.sh`）: 17 件すべて期待どおり（既存 14 件＋debug_wa、debug_tle、debug_stderr_big）。go-judge に残った fileId 0 件、bench_ms 253。既存 14 件は outputs が NULL であることも確かめた。debug_wa は 4 ストリーム、debug_tle は user の 2 ストリーム、debug_stderr_big は user_stderr が 1,048,576 バイトで truncated。GCS の中身の長さが saved と一致。
- backend: 提出の `?debug=1`（admin_or_writer? でなければ 403）、`Api::SubmissionPolicy#output_streams`、出力の API `GET /api/contests/:slug/submissions/:id/testcase_results/:testcase_result_id/outputs/:stream`（403 / 404 / 410 / 200）、シリアライザの `debug` と `outputs`、順位表からデバッグ提出を除く、`docs/api-docs.yaml`。`bin/rails test` 514 件成功、migrate → rollback → migrate で schema.rb が戻る。
- frontend（`feature/go-judge` を master から作った）: 提出フォームのチェックボックス（`NUXT_PUBLIC_DEBUG_SUBMISSION` が true のときだけ）、一覧と詳細の「デバッグ」の印、ジャッジ結果の表で出力を開閉（開いたときだけ取得、途中まで・期限切れ・保存失敗の表示、ダウンロード）。`pnpm lint`（警告は既存の 10 件だけ）と `pnpm build` が通る。`.vue` の型チェック（vue-tsc）は入っていないのでしていない。
- 手元の画面（2026-11-28）: 開発 DB の写し（mofe_s7b）、確認専用の fake-gcs、`MOFE_GCS_ENDPOINT` を付けた backend（3001 番）、手元の worker（dev-sandbox）、frontend のビルドと同一オリジンのプロキシで確かめた。writer で練習コンテストの課題にデバッグ提出 → 一覧と詳細に「デバッグ」の印 → 詳細でケースを開くと 4 ストリーム（提出の stdout「Hello Wrold」、stderr、checker の stdout（空）、checker の stderr「wrong answer word 2 differs …」）が見える。stderr に 2 MiB 書いた提出は「先頭 1.0 MiB まで」「途中まで」と出る。member は API で確かめた（デバッグ提出は 403、出力の API は 403、詳細に outputs のキーが無い。member のブラウザでのログインは、手元の 8000 番の開発サーバと cookie を共有してしまうのでしていない）。1回目の画面で、出力を開くとジャッジ結果の表が横にはみ出したので直した（3355c82）。確認に使った DB の写しとコンテナは消した。
- x86_64（Actions、774635c まで push）: すべて success。
  - e2e.yml（`SANDBOX=prod`、`mofe-judge-sandbox:sha-d184f42`、AMD EPYC 7763）: https://github.com/mofecoder/mofe-judge-main/actions/runs/46045170011 。17 件すべて期待どおり（debug_wa 4 ストリーム × 3、debug_tle 2 ストリーム × 3、debug_stderr_big 4 ストリーム × 3。ほかの 14 件は outputs が NULL）、go-judge に残った fileId 0 件、bench_ms 277。
  - worker.yml: https://github.com/mofecoder/mofe-judge-main/actions/runs/46045170037 （integration に db_judge の outputs のテストと `sqlx prepare --check`）。
  - images.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46045170092 、gojudge-facts.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46045170042 。
- backend と frontend の feature/go-judge は push していない（Actions に関係しないため）。

## S7c のメモ
- worker: `src/notify/`（`discord.rs` の Discord と Message / Embed、`healthcheck.rs` の Healthcheck、`stall.rs` の StallMonitor、`mod.rs` の Notifier と集約）、`src/db/queue.rs`（判定待ちの件数と待ち時間、詰まりを確かめる worker、コンテストの slug）、`[notify]` の設定（`MOFE_NOTIFY_DISCORD_WEBHOOK`、`MOFE_NOTIFY_HEALTHCHECK_URL`、`MOFE_NOTIFY_SITE_URL`、`MOFE_NOTIFY_QUEUE_STALL_MINUTES`）。IE は `judge_submission`（Fatal と、最終結果が IE）と slot の `GaveUp` で送る。heartbeat で ping と詰まりの確認。止めるときは flush（最大 10 秒）。
- 実装で決めたことは decisions.md（S7c）。主なもの: lease を失っていたら IE を書かず通知もしない（`finish` が LostLease を返す）、メンションは無効、e2e の webhook は compose のサービス（計画の host.docker.internal から変えた）。
- **通知は Embed にした**（作業の途中でユーザーの要望。decisions.md）。IE は赤、詰まりは橙、解消は緑。content は1行の要約。
- テスト（Mac、MariaDB 10.0.38 と fake-gcs あり）: 179 件すべて成功（追加 32 件: notify の単体 13 件、tests/notify.rs 15 件（Discord の 429・5xx・4xx・切り詰め、Healthchecks.io は DB か go-judge が失敗したら送らない、集約・あふれ・flush は時計を止めて）、db_judge の queue_snapshot・詰まりを確かめる worker・slug の 3 件、job の理由 1 件）。`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`SQLX_OFFLINE=true cargo build`、`cargo sqlx prepare --check -- --all-targets` も通る。
- e2e（Mac、`SANDBOX=dev tools/e2e.sh`）: 18 件すべて期待どおり（足した ie_checker_ce を含む）。webhook には IE の通知が1通だけ届き、提出 18、コンテストの提出の画面へのリンク、checker のコンパイルエラーが入っていた。ほかの提出の通知と詰まりの通知は無い。go-judge に残った fileId 0 件、bench_ms 242。e2e は最初の heartbeat（起動の 30 秒後）より前に終わるので、Mac では ping は 0 回。
- 本物の Discord（テスト用のチャンネル）と Healthchecks.io（period 1 分、grace 3 分）で確かめた（2026-11-28、e2e の環境を残し、`MOFE_NOTIFY_QUEUE_STALL_MINUTES=1`、`MOFE_NOTIFY_SITE_URL=https://mofecoder.com` の worker を起動）。届いた文面:
  - 14:09:14 「🔴 **IE**: 提出 19」＋赤い Embed（title「IE: 提出 19」が `https://mofecoder.com/contests/e2e-contest/submissions/19` へのリンク、checker のコンパイルエラーのコードブロック、問題 3、worker: notify-check）。IE を5件まとめて入れたうち最初の1件で、すぐ届いた。
  - 14:10:14 「🔴 **IE**: 4 件」＋赤い Embed 4つ（提出 20〜22 と、やり直しの上限の提出 23「判定のやり直しが上限を超えた（4 回目の確保…）」）。最初の1通から 60 秒後に1通にまとまった。
  - 14:11:14 「⏳ **判定待ちが詰まっている**」＋橙の Embed（いちばん古い提出が 2 分待っている、判定待ち 1 件）。worker の accepting を切り、2 分前の WJ を入れた。検知は 14:11:07 の heartbeat で、前の通知の 60 秒の集約のあいだだったので 14:11:14 に送られた。
  - 14:12:40 「✅ **判定待ちの詰まりが解消した**」＋緑の Embed（知らせてから 1 分）。accepting を戻して判定された後の heartbeat で、集約のあいだではないのですぐ送られた。
  - その前（14:00〜14:03）に文だけの形でも IE・集約・詰まりが届くことを確かめ、ユーザーの要望で Embed に変えてから上をやり直した。
  - 30 分おきの送り直しは単体テストだけで確かめた。
  - Healthchecks.io: 1回目（14:09 起動、14:13:04 に SIGTERM で停止）は ping が届き、最後の ping（14:12:40）の約4分後に down になったが、チェックで Discord への連携を有効にしていなかったので Discord には来なかった。連携を有効にして2回目（14:21:22 起動、ping は 14:21:52 と 14:22:22、14:22:45 に停止）は、up と down の両方が Discord に届いた（down は最後の ping から period 1 分 ＋ grace 3 分の約4分後）。（worker は ping をログに出さないので、止める合図の後に ping を送らないことは、止めた後に down になったことで確かめた）。
- 確認の後、ユーザーが文言を直した（「ジャッジが詰まっています」「ジャッジの詰まりが解消しました」「最初の通知から N 分」「提出 #N」、field「問題 ID」「ジャッジ待ち」、詰まりの footer は worker だけ。c1f2408）。上の届いた文面は直す前のもの。テストと e2e の判定を合わせ、テスト 179 件と Mac の e2e 18 件が通ることを確かめた。
- x86_64（Actions）: すべて success。
  - e32a766（文だけの形）: e2e.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46110014655 （18 件すべて期待どおり、通知 1 通、実行が長く ping も 1 回届いた、bench_ms 282）、worker.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46110014695 、images.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46110014665 。
  - 090b389（Embed）: e2e.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46111571710 （18 件すべて期待どおり、通知 1 通（Embed、リンク付き）、go-judge に残った fileId 0 件、bench_ms 181。ランナーの CPU は AMD EPYC 9V45 で、前回までの 7763 と違う）、worker.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46111571773 、images.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46111571738 （sandbox と smoke が success、gcc は skip）。
  - a4deee5（文言の修正 c1f2408 を含む）: e2e.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46112691391 （18 件すべて期待どおり、通知 1 通「🔴 **IE**: 提出 #18」、ping 1 回、go-judge に残った fileId 0 件、bench_ms 278、AMD EPYC 7763）、worker.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46112691388 、images.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46112691392 。
- 手元の確認に使ったコンテナ（mofe-notify-check と e2e の環境）は消した。webhook と ping の URL は `~/.config/mofe-judge/notify-check.env`（リポジトリの外）にある。

## 次にやること
- S9: 本番用の Discord のチャンネルと webhook、サーバごとの Healthchecks.io のチェック（period 1 分、grace 3 分、Discord への連携）をユーザーが用意する。deploy.md に設定（`[notify]`）、cutover.md にデプロイのときにチェックを一時停止する手順を書く。
- S8: 言語一覧の移管（judge、backend、frontend。frontend の `feature/go-judge` は S7b で作った）。
- S9: 出力のバケット（`mofe-judge-output`、lifecycle 3日、IAM）の作成コマンドを deploy.md に書く。frontend の `NUXT_PUBLIC_DEBUG_SUBMISSION=true` と backend / worker の `MOFE_GCS_OUTPUT_BUCKET` を本番に設定する。
- S12 を始める前に、詳細設計 ②-8 の D5（インタラクティブの判定の優先順位）をユーザーが決める。
- S9: 本番の MariaDB 10.0.19 で、S5 の migration（`judge_workers` など）が通るかと、TLS（sqlx は PREFERRED で TLS 1.2 以上が必要。だめなら `ssl-mode=disabled`）を確かめる（decisions.md）。
