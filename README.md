# mofe-judge-worker

MofeJudge のジャッジ worker。DB から提出とコードテストを取り、go-judge（https://github.com/criyle/go-judge）にコンパイルと実行を任せて、結果を DB に書く。

決めたことは `docs/go-judge/decisions.md`、本番の手順は `docs/go-judge/deploy.md`、移行の進み具合は `docs/go-judge/PROGRESS.md` にある。

## 構成

### サブコマンド
| コマンド | 内容 |
|---|---|
| `run` | worker を常駐させる（DB からジョブを取ってジャッジする） |
| `languages check <toml>` | languages.toml を検証する |
| `languages export-json [path]` | backend に配る `languages.json` を出す |
| `languages legacy-langs [--sql]` | 旧ジャッジがジャッジする lang を出す（並行運用のあいだだけ） |
| `smoke` | `tests/smoke/<key>/` のケースを go-judge で動かす |
| `shadow` / `shadow-report` | 旧ジャッジの結果と新しい worker の結果を比べる（並行運用のあいだだけ。`docs/go-judge/cutover.md`） |

設定は `/etc/mofe-judge/worker.toml`（`--config` で変えられる）と環境変数 `MOFE_*`。項目は `src/config.rs` と `deploy/example/worker.toml`。

### src
| モジュール | 役割 |
|---|---|
| `worker` | 常駐ループ。slot ごとに「コアを取る → 確保 → パイプライン」を繰り返し、別のタスクで heartbeat とキャッシュの evict を行う |
| `slot` | CPU コアの貸し出し（slot 1 つにコア 1 つ。コンパイルでは空いているコアを借りる） |
| `db` | 確保（lease）、延長、解放、問題とテストケースの読み取り、testcase_results の書き込み、judge_workers |
| `judge` | パイプライン（準備 → コンパイル → 実行 → 記録 → クリーンアップ）、ジャッジ方式（`method::batch`、`method::interactive`）、コードテスト、採点、status の決め方、checker と interactor（testlib） |
| `lang` | languages.toml の読み込みと検証、実行コマンドのプレースホルダー（`{mem_max_mib}` など）、go-judge の `/run` のリクエストの組み立て |
| `memory` | ホストのメモリ予算（起動時の検証）と、ジョブごとのメモリの予約 |
| `gojudge` | go-judge の REST API のクライアントと型 |
| `storage` | GCS のクライアント、テストケースと checker のキャッシュ、デバッグ提出の出力の保存 |
| `notify` | Discord への通知（IE、ジャッジ待ちの詰まり）と Healthchecks.io への ping |
| `text` | 文字列を上限で切る処理 |
| `smoke` | `smoke` サブコマンド |
| `shadow` | `shadow` と `shadow-report` サブコマンド（並行運用のあいだだけ） |

### イメージ
| イメージ | 元 | 内容 |
|---|---|---|
| `ghcr.io/mofecoder/mofe-judge-worker:sha-<7桁>` | `images/worker/Dockerfile` | worker と languages.toml。worker.yml の `image` job が push のたびに作る |
| `ghcr.io/mofecoder/mofe-judge-sandbox:sha-<7桁>` | `images/sandbox/Dockerfile` | go-judge とすべての言語（`/opt/<言語>`）。images.yml が作る |
| `ghcr.io/mofecoder/mofe-toolchain-gcc:<バージョン>` | `images/gcc/Dockerfile` | `/opt/gcc` だけのイメージ。`images/gcc/` が変わったときだけ images.yml が作る |
| `mofe-judge-dev-sandbox:local` | `images/dev-sandbox/Dockerfile` | 手元用の go-judge（C++ と Python だけ） |

## ローカル開発
```console
$ cargo run -- languages check languages.toml
$ docker compose -f compose.dev.yaml up -d --build          # dev-sandbox（5050 番）
$ cargo run -- smoke --gojudge http://localhost:5050 --lang cpp23,python
```
- smoke は `tests/smoke/<key>/` の hello、stdin、recursion、threads に加え、`heap.<ext>` がある言語（Java、Kotlin、JavaScript、TypeScript、C#）では実行時のヒープの上限が問題のメモリ上限に追従するかを `--memory-mib`（デフォルト `512,1024,3072`）の各値で確かめる（deploy.md の 12 の「ヒープの実測」）。
- `run` と `shadow` はメモリ予算と sandbox の shm の大きさが無いと起動しない（下の「メモリ予算」）。/proc/meminfo を読むので Linux（かコンテナ）で動かす。compose.dev.yaml の dev-sandbox（`shm_size: 1gb`）と組むなら、例えば
  ```console
  $ MOFE_WORKER_MEMORY_BUDGET_GIB=4 MOFE_WORKER_SANDBOX_SHM_SIZE=1gb MOFE_SLOTS=1 cargo run -- run
  ```
  （安全上限 floor((MemTotal − 1 GiB − 2 GiB) / GiB) が 4 以上、つまり MemTotal 7 GiB 以上が要る）。
- dev-sandbox は C++ と Python しか入っていない。ほかの言語は images.yml でビルドした sandbox を `docker run --privileged -p 5050:5050 ghcr.io/mofecoder/mofe-judge-sandbox:sha-<7桁>` で動かす（Mac の linux/amd64 エミュレーションでは seccomp を入れられないので `-no-seccomp` を付ける。時間の値は使わない）。
- 手元で backend と組むときは、backend の `MOFE_GCS_ENDPOINT`（fake-gcs）を必ず付ける（無いと本番のバケットにつながる）。

## テスト
```console
$ cargo fmt --check && cargo clippy --all-targets -- -D warnings
$ cargo test                                                  # DB と GCS の要るテストは skip される
```
- **結合テスト**（MySQL 8.4 と fake-gcs-server）:
  ```console
  $ tools/gen-test-certs.sh && docker compose -f compose.test.yaml up -d --wait
  $ MOFE_TEST_DB_URL=mysql://root:root@127.0.0.1:3307/mofe_test MOFE_TEST_GCS_ENDPOINT=http://127.0.0.1:4443 cargo test
  ```
- **sqlx**: クエリを変えたら `cargo sqlx prepare -- --all-targets`（sqlx-cli 0.9.1。`DATABASE_URL` は上のテスト DB）で `.sqlx/` を更新する。CI は `cargo sqlx prepare --check -- --all-targets`。
- **スキーマ**: `tests/schema/schema.sql` は `tools/dump-schema.sh` で backend の開発 DB から作る（backend の migration を足したら作り直す）。
- **e2e**（DB、GCS、go-judge、worker、通知を compose で動かし、提出とコードテストの結果を確かめる）:
  ```console
  $ SANDBOX=dev SHADOW=1 STOP=1 RESILIENCE=1 tools/e2e.sh
  ```
  ケースは `tests/e2e/cases.toml`。worker と shadow はメモリ予算 4 GiB と gojudge の shm（`E2E_SHM_SIZE`、デフォルト `2gb`）で動くので、Docker の MemTotal が 8 GiB 以上要る（Docker Desktop の VM が小さければメモリを増やすか `E2E_SHM_SIZE=1g`）。`SANDBOX=prod` は本番の sandbox（x86_64。e2e.yml）、`SHADOW=1` は shadow 比較、`STOP=1` はジャッジ中の worker を止める、`RESILIENCE=1` は DB の再起動と切断。
- **lint**: shellcheck と ruff は Docker で流す（CI は worker.yml の `lint`。イメージのバージョンも同じ）。
  ```console
  $ docker run --rm -v "$PWD:/mnt" -w /mnt koalaman/shellcheck:v0.11.0 tools/*.sh deploy/*.sh deploy/gce/*.sh
  $ docker run --rm -v "$PWD:/io" -w /io ghcr.io/astral-sh/ruff:0.17.6 check tools/e2e.py images/sandbox/rust/gen-args.py
  $ docker run --rm -v "$PWD:/io" -w /io ghcr.io/astral-sh/ruff:0.17.6 format tools/e2e.py images/sandbox/rust/gen-args.py
  ```

### CI（GitHub Actions）
| ワークフロー | 内容 |
|---|---|
| `worker.yml` | check（fmt、clippy、テスト、languages.json）、lint（shellcheck、ruff）、integration（MySQL と fake-gcs）、image（push のときだけ worker のイメージ） |
| `images.yml` | GCC と sandbox のイメージのビルドと、sandbox での `smoke --all --cpu 1`。落ちたら seccomp を記録だけにして動かし直し、止められた syscall を Summary に出す |
| `e2e.yml` | x86_64 の e2e（`SANDBOX=prod`） |
| `gojudge-facts.yml` | go-judge の挙動の確認（`docs/go-judge/gojudge-facts.md`、`experiments/gojudge/`） |

## デプロイ
本番（GCE の judge-1 と judge-2）の準備、更新、止め方は `docs/go-judge/deploy.md`。台を足すときは `deploy/add-judge.sh <worker の ID>`（deploy.md の 1）。本番の操作はすべて確認を取ってから行う。

### メモリ予算
問題ごとのメモリ上限（`problems.execution_memory_limit`、512〜3072 MB）に合わせ、worker はホストのメモリ予算の中でジョブを同時に動かす（decisions.md の「問題ごとのメモリ上限とメモリ予算」、deploy.md の 12）。`run` と `shadow` で必須の設定:

| 環境変数 | worker.toml | 内容 |
|---|---|---|
| `MOFE_WORKER_MEMORY_BUDGET_GIB` | `[worker] memory_budget_gib` | 予算（GiB）。下限 4、安全上限 floor((MemTotal − shm − 2 GiB) / GiB)。常駐（slot 1、8 GB）は 4、コンテスト（slot 7、32 GB）は 24 |
| `MOFE_WORKER_SANDBOX_SHM_SIZE` | `[worker] sandbox_shm_size` | sandbox の `shm_size`（fileId 用の /dev/shm。`1g`、`896m`、`2gb` など。単位なしはバイト） |

本番では deploy/compose.yaml が `.env` の `MOFE_WORKER_MEMORY_BUDGET_GIB` と `SANDBOX_SHM_SIZE`（sandbox の `shm_size` と同じ値）を渡し、`deploy/setup.sh` が MemTotal から確かめて書く。

### 出力のバケット
デバッグ提出の出力は GCS の `mofe-judge-output` に保存する（`[gcs] output_bucket`。空なら保存しない）。lifecycle で 3 日後に消える。作り方と IAM は deploy.md の 4。

### 通知
- IE とジャッジ待ちの詰まりは Discord の webhook（`[notify] discord_webhook`）。
- worker が止まったことは Healthchecks.io への ping が途切れることで分かる（`[notify] healthcheck_url`。サーバ 1 台にチェック 1 つ）。
- 設定は deploy.md の 5。

## 言語
言語の定義は `languages.toml`、コンパイラとインタプリタは sandbox のイメージ（`images/sandbox/Dockerfile`）の `/opt/<言語>` にある。フィールドは decisions.md の「言語」。

### 言語をアップデートする
1. `images/sandbox/Dockerfile` の ARG を変える（GCC は `images/gcc/Dockerfile` の `GCC_VERSION` と `images/sandbox/Dockerfile` の `GCC_IMAGE` の両方）。ライブラリも同じ。
2. `languages.toml` の `name`（バージョンを含む）と `libraries` を直す。key はバージョンを含まないので変えない（過去の提出の言語名も新しいバージョンで表示される）。
3. `cargo run -- languages check languages.toml`。
4. `tests/languages.rs` の期待値（name、libraries）を直して `cargo test --test languages`。
5. `cargo run -- languages export-json languages.json` → `tools/sync-languages.sh <backend のパス>` で backend の `config/languages.json` にコピーする。
6. push して images.yml（sandbox のビルドと `smoke --all`）を通す。落ちたら Summary の seccomp audit を見る。
7. images.yml の sha を、e2e.yml、`tools/e2e.sh`、`deploy/example/compose.env`、deploy.md、decisions.md の sandbox のタグに書く。e2e.yml を通す。
8. 本番は deploy.md の 11（sandbox と worker を同時に入れ替える → backend → frontend。backend を先に出すと、新しい言語の提出が IE になる）。

### 言語を足す
1. `images/sandbox/Dockerfile` に stage を足して `/opt/<言語>` に置き、最後の stage に `COPY --from` を足す。`images/sandbox/mount.yaml` に `/opt/<言語>` の bind を足す。
2. `languages.toml` に `[[language]]` を足す（key、name、mime、source、compile、artifacts、run、env など。新しい言語に alias は付けない）。
3. `cargo run -- languages check languages.toml`。
4. `tests/smoke/<key>/` に 9 ファイル（`hello`、`stdin`、`recursion`（10^6 段）、`threads` のソースと期待出力、`stdin.in`）を足す。深さを変えるときは decisions.md の「smoke の深さの例外」に書く。
5. `tests/languages.rs` の言語の数と key の並びを直す。
6. 「言語をアップデートする」の 5〜8 と同じ。frontend の `app/plugins/codemirror.client.ts` に、mime に合う CodeMirror のモードを足す。

**旧ジャッジとの並行運用のあいだは、languages.toml の alias を変えない**（`tests/languages.rs` の `legacy_langs_match_legacy_judge` が落ちる。旧ジャッジの言語の振り分けが崩れるため）。
