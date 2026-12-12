# 実装プロンプト 2 — ジャッジ側（Rust・go-judge）

このリポジトリで問題ごとの提出メモリ上限と、ホストのメモリ予算に応じた同時実行制御を実装してください。AGENTS.md に従い、設定例、デプロイ手順も更新してください。本番環境への適用は別作業です。

Rust の検証は外部サービス不要のテスト全体、x86_64 でのヒープ実測と対象 5 言語の smoke を行う。Web 側のテスト、全言語 smoke、外部 DB・GCS を使う結合テストと負荷試験は対象外。

## Web 側との契約

Rails 側の migration で problems.execution_memory_limit が INT NOT NULL DEFAULT 1024 として追加される。ジャッジ側で本番 DB 用の migration は作らない。DB 値は MB 表示に対応する整数で、以下の検証と換算を一か所で定義する。

- 既定値は 1024 MB。入力は 512〜3072 MB の範囲で 128 MB 刻みの整数とする。Rails・Nuxt・Rust で下限を 512 MB に揃える。
- 1024 MB だけは互換性のため従来の DEFAULT_MEMORY_LIMIT（1,024,000 KiB）を維持する。それ以外は入力値 × 1,048,576 バイトとする。バイト換算はワーカーで行う。結果の execution_memory は従来どおり使用量を KB で保存する。
- src/db/problem.rs の Problem と SELECT に列を追加する。許可値を検証して u64 のバイト数に変換する。未知の値は問題設定の異常として Fatal / IE にし、無制限実行や無限待機を防ぐ。
- src/judge/pipeline.rs の prepare_plan で RunLimits に反映する。通常・checker・インタラクティブ・再ジャッジ・shadow で同じ設定を使用する。src/lang/request.rs の送信値と src/judge/status.rs の MLE 判定が同じ上限を使うことを確認する。結果の使用量は従来どおり KB で記録する。
- コードテスト、起動ベンチ、smoke の既定値、コンパイルの 2 GiB、checker と interactor 各 1 GiB は維持する。

## ホストによるヒープ設定の差を抑える

- images/sandbox/mount.yaml には /sys/fs/cgroup の明示的なマウントがない。既定ヒープや判定の差は仮説として扱い、変更前後を下記の方法で比較する。調査報告だけで終えず、実行時の上限をホスト RAM に依存させない。
### 実行コマンドのプレースホルダー

- src/lang/mod.rs の Language に省略時は空の run_env（KEY=VALUE の配列）を追加する。実行環境は BASE_ENV、env、run_env の順で同名キーを上書きする。compile は既存の env までを使い、dotnet publish 等に実行専用の値を渡さない。
- 使える場所は run の各引数と run_env の値だけ。src/lang/request.rs の request::run で RunLimits.memory_limit から次の 2 種だけを共通関数で一度展開する。引数の再分割や言語キーによる分岐はしない。通常・対話の提出側、再ジャッジ、shadow、コードテスト、smoke、起動ベンチで同じ経路を使う。
  - `{mem_max_mib}` は実効バイト数 ÷ 1,048,576 の十進表記。既定の 1024 MB では 1000。
  - `{mem_max_bytes_hex}` は実効バイト数の小文字 16 進表記（0x なし）。既定値は `3e800000`。
- 言語定義の読み込みと languages check で同じ構文を検証する。未知の名前、閉じ忘れ、空のトークン、run_env の不正なキーや書式を言語・フィールド名付きで拒否する。run と run_env の値で文字としての左波括弧は `{{` と書き、右波括弧単体はそのまま残す。例えばシェルの `${var}` を渡す定義は `${{var}` と書く。エスケープした結果を再展開しない。compile、env、[testlib] 等ではメモリ用トークンを禁止し、通常のシェル構文は変更しない。
- languages.toml の変更は次のとおり。既存のスタック・GC 設定は維持する。
  - Java・Kotlin は `java -Xms64m -Xmx{mem_max_mib}m -Xss512m -XX:+UseSerialGC -jar Main.jar` の順にする。初期ヒープは全上限で 64 MiB に固定する。Kotlin の JAVA_OPTS は変更しない。
  - JavaScript・TypeScript は `--max-old-space-size={mem_max_mib}` を Node のスクリプト名より前に置く。
  - C# は `run_env = ["DOTNET_GCHeapHardLimit={mem_max_bytes_hex}"]` を設定する。実行は ./Main のままにする。
- `/languages` には `-Xmx{mem_max_mib}m` 等をそのまま表示する。display_command と JSON 出力には未展開の run を渡し、run_env は公開しない。`cargo run -- languages check languages.toml` と `cargo run -- languages export-json languages.json` を実行し、Web 側に生成物を引き渡す。
- 各設定はヒープや GC 管理領域を対象とする。プロセス全体の制限と MLE 判定は go-judge と既存の判定処理に任せ、ランタイムの OOM を一律に MLE に変換しない。
- 既定値でも GC や実行時間が変わり得る。互換性の保証対象は従来のバイト上限であり、全提出の判定一致は保証しない。Node のスタック設定と PyPy の再帰に関する低上限時の注意を Web 側に共有する。

## メモリ予算と並列制御

| 構成 | CPU slot | SANDBOX_SHM_SIZE | ワーカーの予算 | 予算と tmpfs を除いた余裕の目安 |
| --- | ---: | ---: | ---: | ---: |
| 常駐 2 コア・8 GB | 1 | 1g | 4 GiB | 3 GiB |
| コンテスト 8 コア・32 GB | 7 | 2g | 24 GiB | 6 GiB |

1. deploy/setup.sh で各ホストの /proc/meminfo の MemTotal と実際の SANDBOX_SHM_SIZE から予算を再算出する。標準構成は上表の予算を目標とし、OS・worker 用に最低 2 GiB を残す案とする。安全上限は floor((MemTotal − shm − 2 GiB) / GiB)。公称 RAM と MemTotal の差を考慮し、標準構成で目標が入らなければ明示的に設定を見直す。未知の構成は予算の明示指定を求める。deploy/add-judge.sh のコピー対象からホスト固有値を除き、既存 .env や worker.toml の値も両方向に検査する。
   - run と shadow では環境を問わず予算（worker.memory_budget_gib / MOFE_WORKER_MEMORY_BUDGET_GIB）と sandbox の shm サイズ（worker.sandbox_shm_size / MOFE_WORKER_SANDBOX_SHM_SIZE）を必須にする。smoke、languages、shadow-report 等には要求しない。worker 自身の /dev/shm サイズで代用しない。予算外は fileId 用 /dev/shm のみ。/w（128m）と /tmp（256m）は実行側のメモリに含める。
   - deploy/compose.yaml の sandbox の `shm_size` と worker・shadow の `MOFE_WORKER_SANDBOX_SHM_SIZE` の 3 か所すべてに `${SANDBOX_SHM_SIZE:?SANDBOX_SHM_SIZE を .env に書く}` を指定する。既定値は設けず、未設定・空文字なら Compose の構成解決時にエラーにする。deploy/example にも明記する。
   - setup.sh は現在 MOFE_SLOTS の手動指定時に shm の設定を省略する。この経路でも明示済みの SANDBOX_SHM_SIZE を尊重し、未設定なら手動指定した slot 数から算出して .env に書く。予算計算には最終的に採用した値を使う。
   - worker は shm サイズをバイトに正規化する。単位なしの正整数はバイトとして扱う（例として `2` は 2 バイト、`2g` は 2 GiB）。少なくとも 1g、896m、1gb、2gb を扱い、m・mb は MiB、g・gb は GiB とする。ゼロ、負数、桁あふれ、未対応の表記は推測せず拒否する。1.5g や 1GiB への対応は任意とする。
   - compose.e2e.yaml は worker とそこから起動する shadow に予算と shm を渡す。CI の実効 MemTotal でも安全上限を満たすようにする。予算 4 GiB、既存 shm 2gb なら MemTotal が 8 GiB 以上必要なので、足りない場合は E2E の slot 数と必要な fileId 容量に合わせて shm を調整するか、十分な RAM の runner を使う。compose.dev.yaml は sandbox のみなので、既存の 1gb と対応するローカル run / shadow の予算・shm 設定例を README に記載する。
   - 起動時に実効設定を再検証する。必須値の欠落、最大ジョブの必要量未満、安全上限超過、数値変換や Semaphore の範囲外なら理由を示して起動を拒否する。最小予算は最大の対話問題とコンパイル等の必要量から導く。一律 4 GiB の暗黙値は使わない。起動ログに MemTotal、shm、予算、slot 数、既定問題の最大並列数 min(slots, 総 permit ÷ 16) を出し、全 slot を使えない場合は警告する。
2. 既存の CorePool と go-judge の parallelism は維持する。1 ホストに本番 worker 1 プロセスを前提に、全 slot で tokio::sync::Semaphore を共有する。1 permit を 128 MiB とし、予算 GiB × 8 を総数とする（常駐 32、コンテスト 192）。乗算のオーバーフローを検査し、必要数を acquire_many_owned 等で一括取得する。複数 worker や shadow を同じホストで別プロセスとして同時に動かすと予算は共有されないため、運用手順に明記する。
3. 初期実装ではジョブ単位でピークを予約する。提出分 n は DB 値 ÷ 128 permit（1024 は 8）。通常・checker 付きは max(16, n)、インタラクティブは max(16, n + 8)、コードテストは 16 permit。コンパイル・提出・後続 checker は順次実行なので合算しない。interactor だけは提出と同時に動く。コンパイルなしでも保守的に最低 16 permit とする。実行中の追加取得は禁止する。
4. build_judge で Judge に共有セマフォを持たせる。run_leased の中で問題取得 → 判定方式の特定 → 一括予約 → stage(Compiling) → 残りの準備の順にする。待機中は WJ / WR を維持し、問題を二重取得しない。method_for によるコンパイルと追加コアの取得より前に予約する。shadow も同じ経路を使う。Plan に予約ガードを保持し、コードテストもコンパイル前から終了まで同様に保持する。
5. 待機中も lease を延長する。src/judge/runner.rs の Cancel は現在通知がないため、最初の理由を保持する watch 等で事前キャンセルも検出し、予約待ちと競合させる。取得直後にも再確認する。実行開始後の lease 喪失では既存の /run 完了待ちを守り、停止時は run_leased の select! で中断する。全終了経路でガードを自動解放する。
6. 待機中は slot のコアと evict の読み取りロックを保持する。force_evict の書き込み待ちが後続の受付も遅らせ得ること、確保時に judge_attempts が増えるので待機中の停止も試行を消費することを運用資料に記載する。go-judge の実行時間は変更せず、elapsed_ms に含まれる予約待ちを memory_wait_ms として予約量・予算とともに記録する。

## スキーマ同期と検証

- Rails の migration 済み開発 DB から tools/dump-schema.sh で tests/schema/schema.sql を更新する。テスト DB に新しい列があることを確認し、DATABASE_URL をテスト DB に向けて cargo sqlx prepare -- --all-targets で .sqlx/ を更新する。実 DB に接続できない場合は未検証箇所を明示する。
- tests/common/mod.rs は列を省略して DB の既定値を利用する。小規模テストで上限変換（512、1024、3072、刻み違反）、予約量（通常最大 24、対話最大 32、コードテスト 16）、待機中の lease 喪失と枠の返却、shm の単位と異常値を確認する。
- tests/languages.rs で実行可能な全言語について 512、1024、3072 MB の request::run を生成する。現在の定義の引数と環境変数に未展開のトークンが残らず、Java・Kotlin の -Xms64m と -Xmx512m / -Xmx1000m / -Xmx3072m が -jar より前、Node のオプションが Main.js より前にあることを固定する。C# の値は順に 20000000、3e800000、c0000000 とし、コンパイルに混入しないことを確認する。未知・禁止トークン、エスケープ、環境変数の上書き、未展開の JSON 表示も検証する。
- cargo fmt --check、cargo clippy --all-targets -- -D warnings に加え、MOFE_TEST_DB_URL と MOFE_TEST_GCS_ENDPOINT を未設定にして cargo test --test languages と cargo test 全体を実行する。SQLx 準備用のテスト DB は別途必要。変更したスクリプトは README の lint 手順に従う。
- x86_64 の 8 GB・32 GB 相当の検証機で同じ本番相当の sandbox イメージを使う。変更前後で 512・1024・3072 MB の RunLimits を与え、実際の request::run が生成したリクエストを go-judge に送り、**提出プログラム自身の標準出力**を採取する。変更前も検証用に同じ上限を渡す。引数の手組みや別起動の java -XX:+PrintFlagsFinal だけで済ませない。
- Java・Kotlin は Runtime.getRuntime().maxMemory()、JavaScript・TypeScript は v8.getHeapStatistics().heap_size_limit、C# は GC.GetGCMemoryInfo().TotalAvailableMemoryBytes を記録する。各指標は指定値との完全一致を求めず、同じ言語・同じ上限でのホスト間の差と、上限変更への追従を確認する。両検証機で `cargo run -- smoke --gojudge <URL> --lang java,kotlin,javascript,typescript,csharp` も実行する。環境がなければ未実測・未実施の範囲を報告する。

## 段階 3 での解禁とロールバック

- 本番は新旧並行運用中（MOFE_JUDGE_LANGUAGES=both、Rust worker の legacy_judge=true）。段階 4 を待たずに解禁する。旧ジャッジ（legacy/coexist）は 1024 MB 固定のまま稼働させる。未対応の旧バージョンの Rust worker とは区別する。
- Rails migration を先行し、Web の受付制御を全インスタンスへ配布する。解禁まではサーバーで 1024 以外の保存を拒否し、UI も無効にする。全 Rust worker と増設時の起動設定を更新し、未対応の Rust worker が受注しないこと、ホスト別予算とヒープ設定を確認してから Web で解禁する。
- 並行運用中は 1024 MB 以外の問題で旧言語の新規提出・再ジャッジを backend が 422 で拒否する。一括処理は該当提出が 1 件でもあれば変更前に全件を拒否し、該当件数を表示する。1024 MB では既存の言語制限を維持する。段階 4 で旧言語の過去提出を Rust が扱うようになったら、実際の配送先に合わせてこの追加制限を解除する。
- Rust worker は自分で DB からジョブを取得する。初回リリース時に execution_memory_limit 対応の最初の worker イメージタグとコミットを judge の docs/go-judge/deploy.md に記録する。1024 以外の設定が残っている間は、その版より前のイメージを起動しない。増設・自動再起動用の設定も対象にする。
- ロールバック時は設定変更を止め、旧言語の受付制御を維持する。対象の judge_workers.accepting を false にし、反映と処理中ジョブの完了を確認して停止する。互換性のある版だけを起動し、タグと設定を確認してから受付を再開する。対応版がない場合は停止を維持する。値の一律書き換えや結果の削除はしない。本番操作は別作業とし、変更内容と未確認事項を報告する。
