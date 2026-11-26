# go-judge 移行の確定事項

作業計画（https://claude.ai/artifact/EVmcFLHE92hJwVq6SuGj4t）の「決まっていること」の写し（2026-11-26）。
以後の変更は末尾の「変更」に追記する。計画と食い違うときはこのファイルを正とする。

## 詳細設計の要決定（すべて推奨案）
- **D1 判定途中の状態の書き換え**: 続ける。判定中かどうかは判定トークンで判断し、Rails の順位表の条件を2か所変える。
- **D2 出力の上限**: 64 MiB で始める。
- **D3 checker の終了コード 3**: IE にし、checker の stderr をログに残す。
- **D4 実行時間**: CPU 時間と wall 時間の大きいほうで判定・表示する。clockLimit は TL + 1 s。

## 受け入れた挙動の変化
| | 今（isolate） | go-judge 移行後 |
|---|---|---|
| A1 | 実行時にコンテナのコアをすべて使え、プロセス数にも上限がない | 1コアに固定（cpuSetLimit）。プロセス数の上限は 32（言語ごとに変更可）。並列化で速くする解答は遅くなる |
| A2 | 出力の上限は 200 MB | 64 MiB（D2） |
| A3 | checker の終了コード 3 は WA | IE（D3） |
| A4 | コンパイルが時間切れになると IE | CE |
| A5 | 同じ提出のテストケース間で、/judge と /root に書いたファイルが残る | 実行ごとに空の作業ディレクトリになる |
| A6 | コンパイルはサンドボックスの外で動き、ネットワークも使える | ネットワークは使えない。C# などは依存をイメージに事前に入れておく |

## ③〜⑧ で推奨案として決めたこと
- **languages.toml のフィールド**: key、name、mime、source（ファイル名）、compile（args の配列。なければインタプリタ言語）、artifacts（copyOutCached する成果物）、run、env、template（copyIn する雛形のディレクトリ）、proc_limit、compile_cores、active、aliases（過去の lang の値）、libraries（HTML。今の languages.ts と同じ）
- **言語一覧の受け渡し**: judge で languages.json を生成し、backend の config/languages.json にスクリプトでコピーする。frontend は GET /api/languages で受け取る
- **イメージ名**: ghcr.io/mofecoder/mofe-toolchain-gcc:<ver>、ghcr.io/mofecoder/mofe-judge-sandbox:<YYMM>、ghcr.io/mofecoder/mofe-judge-worker:<sha>
- **秘密情報**: judge サーバの /etc/mofe-judge/ に置き、compose で読み取り専用でマウントする（DB の接続情報、GCS の鍵、go-judge の auth token）
- **コンパイルのコア数**: compile_cores で言語ごとに複数のコアを使えるようにする（Rust、C# など）。既定は 1
- **stackLimit**: メモリの上限と同じ値にする（今の「実質無制限」に近づける）
- **checker の stdout の上限**: 64 KB（詳細設計の 4 KB から上げる。MofeJudge::Score を確実に読むため）

## 変更
- 2026-11-26（S2）**言語の key**: `cpp23`、`python` のような短い名前にする。旧 innerName（`cpp23_gcc:12.2.0` など）は aliases に入れる。S4 以降の言語もこれに従う。
- 2026-11-26（S2）**Python の配置**: `/opt/python`（`/opt/python/bin/python3`）。C++ は `/opt/gcc`、ライブラリは `/opt/ac-library`、`/opt/testlib`。
- 2026-11-26（S2）**サンドボックスの mount.yaml**: go-judge 公式の mount.yaml は `/opt` を見せないので、イメージで `/opt/<ツールチェーン>` を読み取り専用の bind として足す（images/dev-sandbox/Dockerfile。S4 の本番イメージも同じ）。
- 2026-11-26（S2）**env**: 既定は `PATH=/usr/bin:/bin`、`HOME=/w`。languages.toml の `env` で同じ KEY を上書き・追加する（cpp23 は `PATH=/opt/gcc/bin:/usr/bin:/bin`）。
- 2026-11-27（S3）**GCC のバージョン**: 15.3.0（計画どおり 15 系の最新。16.2.0 も出ているが、上げるかは S4 以降で判断する。`images/gcc/Dockerfile` の `ARG GCC_VERSION` だけ変えればよい）。`--disable-bootstrap` でビルドし（CI の時間を減らすため）、gmp / mpfr / mpc / isl はツリー内で静的リンクして `/opt/gcc` だけで動くようにする。toolchain イメージは `FROM scratch` で `/opt/gcc` だけを持つ。
- 2026-11-27（S3）**sandbox の base**: `criyle/go-judge:v1.14.2`（Debian 13）を FROM にし、apt の binutils と libc6-dev を足す。mount.yaml は `images/sandbox/mount.yaml` に自前で持ち、使わない言語の項目（fpc、mono、ghc、java、passwd、dotenv）を外した。S4 で言語を足すときは `/opt/<ツールチェーン>` の bind をここに足す。
- 2026-11-27（S3）**images.yml のトリガ**: 計画では「GCC は手動、sandbox はタグと手動」だが、workflow_dispatch は既定ブランチにファイルが無いと使えないので、feature/go-judge への push でも動かす。GCC は `images/gcc/**` が変わったときだけビルドする。sandbox のタグは `<YYMM>` と `sha-<短い sha>`（smoke は sha のほうを使う）。
- 2026-11-27（S3）**Fortran の smoke の threads**: Fortran には標準のスレッドが無く OpenMP も使わないので、同じ計算を逐次で行うケースにした。
- 2026-11-27（S6）**GCS のバケット**: 2つに分ける。`source_bucket`（既定 `cafecoder-submit-source`。提出のソースと `checker_sources/…`）と `testcase_bucket`（既定 `cafecoder-testcase`。`<uuid>/input|output/<name>`）。env は `MOFE_GCS_SOURCE_BUCKET`、`MOFE_GCS_TESTCASE_BUCKET`（`MOFE_GCS_BUCKET` は廃止）。
- 2026-11-27（S6）**GCS のクライアント**: 公式・非公式の SDK を使わず、JSON API の list と get（`alt=media`）だけを reqwest で呼ぶ（src/storage/gcs.rs）。使うのが2つの読み取りだけで、SDK は依存が大きく版の追従も重いため。トークンは gcp_auth 0.13（`credentials` があればそのサービスアカウント鍵、無ければ既定の探し方）。endpoint が既定以外（fake-gcs-server）なら認証しない。再試行は 5xx / 429 / 通信エラーだけ、指数バックオフ（200ms から）で最大3回。オブジェクト名は1つのパス要素として符号化する（`/` は `%2F`）。
- 2026-11-27（S6）**テスト DB**: MariaDB 11.8（compose.test.yaml、3307 番）。tests/schema/schema.sql は tools/dump-schema.sh で backend の開発 DB（mysql:8.0）から作る。照合順序の置き換え（`utf8mb4_0900_ai_ci` → `utf8mb4_unicode_ci`）は sed に入れてあるが、c7b8645 時点のダンプには該当が無く、実際には何も置き換えていない。テストは外部キーの先（users、contests）を作らず、接続ごとに `FOREIGN_KEY_CHECKS = 0` にする。
- 2026-11-27（S6）**abandon の status の戻し先**: 確保したときの status が `WR` なら `WR`、それ以外（`WJ`、lease 切れで回収した `CP` / `WIP` など）は `WJ`。`Lease.requeue_status` に持つ。
- 2026-11-27（S6）**通常の確保の judge_attempts**: 計画の `judge_attempts = 1` ではなく `judge_attempts + 1` にする。新規とリジャッジ後は 0 なので同じく 1 になり、abandon で戻した提出は数え続けるので、やり直しが無限に続かない（上限 3 を超えたら IE）。
- 2026-11-27（S6）**IE にするときの更新**: `status = 'IE'`、トークンと lease を NULL、`updated_at = NOW(6)`。point などは書かない。release と set_status も `updated_at = NOW(6)` を書く（abandon と extend は書かない。待ち行列の順番を変えないため）。
- 2026-11-27（S6）**worker_id**: `[db] worker_id`（`MOFE_DB_WORKER_ID`）。無ければ起動時に `<hostname 37文字まで>-<ULID>` を作る。
- 2026-11-27（S6）**キャッシュの場所**: `[cache] dir`（worker から見た場所）と `sandbox_dir`（go-judge から見た場所。既定 `/cache`）を持ち、sync_testcases は sandbox_dir 側のパスを返す。
- 2026-11-27（S6）**checker の既定パス**: `problems.checker_path` が NULL（または空）のときは `checker_sources/wcmp.cpp`（source バケット）。Rails（app/models/problem.rb、problems_controller.rb）と同じ。旧 judge の `checker_path/wcmp.cpp` は誤りで、バケットに `checker_path/` は存在しない（`checker_sources/wcmp.cpp` があることはユーザーが確認した）。
