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
- 2026-11-27（S4）**言語の版**: 言語もライブラリも最新版にする（ユーザーの決定）。2026-11-27 に調べた値。版は images/sandbox/Dockerfile の ARG にある。

  | 言語 | 版 | 入手元 → 置き場所 |
  |---|---|---|
  | Python | CPython 3.15.2（numpy 2.5.5、scipy 1.18.1、networkx 3.7、sympy 1.14.0、sortedcontainers 2.4.0、bitarray 3.12.4、ac-library-python 27fdbb7） | python-build-standalone 20261124 → `/opt/python` |
  | PyPy3 | 3.12-v8.0.1（networkx、sympy、sortedcontainers、bitarray、ac-library-python は Python と同じ版。numpy は無し） | downloads.python.org → `/opt/pypy` |
  | Java | Temurin 27.0.1.1+4（計画の 27.0.1 の後に出た修正版） | Adoptium → `/opt/java` |
  | Kotlin | 2.4.21（実行は Java 27） | GitHub releases → `/opt/kotlin` |
  | Go | 1.27.4 | go.dev → `/opt/go` |
  | C# | .NET SDK 11.0.100、ac-library-csharp 4.1.4 | builds.dotnet.microsoft.com → `/opt/dotnet`、`/opt/csharp/{template,nuget}` |
  | Rust | 1.100.0、edition 2024、crate 62 個（images/sandbox/rust/Cargo.toml） | standalone installer → `/opt/rust`、`/opt/rust-deps` |
  | Ruby | 4.0.10（YJIT）、rbtree 0.4.7、sorted_set 1.1.0、ac-library-rb 1.2.0 | ソースからビルド → `/opt/ruby` |
  | Perl | 5.44.0 | ソースからビルド → `/opt/perl` |
  | Raku | Rakudo 2026.11-01 | rakudo.org のバイナリ → `/opt/raku` |
  | Nim | 2.4.2、Nim-ACL 9c4232d | nim-lang.org → `/opt/nim`、`/opt/nim-acl` |
  | Crystal | 1.22.3 | GitHub releases → `/opt/crystal` |
  | Bash / Text / dc | bash 5.2.37、coreutils 9.7 の cat、dc 1.4.1（GNU bc 1.07.1） | Debian 13 |
- 2026-11-27（S4）**template の扱い**: 雛形（C# の Main.csproj と restore 済みの obj/）はサンドボックスのイメージの中にあり、worker からは読めないので copyIn しない。`template` がある言語のコンパイルは `["/bin/sh", "-c", "cp -a \"$0\"/. . && exec \"$@\"", <template>, <compile...>]` に包む（src/lang/request.rs の `compile_args`）。C# は builder の `/w` で restore するので、サンドボックスの `/w` でも obj/project.assets.json のパスが合う。
- 2026-11-27（S4）**旧言語**: languages.ts の isOutdated の項目（重複を除いて 45 件）を `active = false` で languages.toml に入れる。key は旧 innerName、name と mime だけ（`source` は active でなければ省略できるようにした）。`perl:5.36.0` は今の Perl と旧言語の両方にあったので、今の Perl の alias にした。**リジャッジで旧言語を今の言語に読み替えない**（コンパイラの版が変わると結果が変わりうるため）。
- 2026-11-27（S4）**PyPy の numpy**: 外す。numpy 2.5.5 は PyPy 3.12-v8.0.1 向けの wheel が無く、ソースからのビルドも `pythoncapi_compat.h` の `PyFrame_GetCode` などが PyPy の宣言と衝突して失敗する。
- 2026-11-27（S4）**Rust の crate**: language-update の Cargo.toml の crate を最新版に上げた（rand 0.10 は `small_rng` と `min_const_gen` の feature が無くなったので feature を外した）。cargo ではなく rustc を直接呼ぶ（`rustc @/opt/rust-deps/args -C linker=/opt/gcc/bin/gcc Main.rs -o Main`）。引数ファイルは images/sandbox/rust/gen-args.py が `cargo build -v` のログで bin に渡された `--extern` から作る（JSON メッセージだと、feature 違いで2回ビルドされた crate のどちらを渡すか決められないため）。cargo 1.100 は成果物を crate ごとの `build/<crate>/<hash>/out/` に置くので、rlib と so を `/opt/rust-deps/deps` に集める。最適化は `-O -C codegen-units=1`。
- 2026-11-27（S4）**Ruby の YJIT**: rustc を使ってビルドし（`--enable-yjit`）、`ruby --yjit Main.rb` で実行する。`RUBY_THREAD_VM_STACK_SIZE` は 1 GiB（仮想メモリの予約だけで、使ったぶんしかメモリに数えない。go-judge は既定で RLIMIT_AS を掛けない）。
- 2026-11-27（S4）**Perl の threads**: `-Dusethreads` なしでビルドする（スレッド対応の perl は全体が遅くなるため）。smoke の threads は fork した4プロセスで確かめる。
- 2026-11-27（S4）**.NET の ICU**: ICU を入れず、SDK も提出も `DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1`（csproj でも InvariantGlobalization）。
- 2026-11-27（S4）**JVM のオプション**: 実行は `java -Xss512m -XX:+UseSerialGC -jar Main.jar`（Java、Kotlin とも）。javac は `-J-XX:+UseSerialGC`。kotlinc は既定の `-Xmx256M` では大きいコードで足りないので `JAVA_OPTS=-Xmx1g -XX:+UseSerialGC`。
- 2026-11-27（S4）**mime**: 画面のエディタの mode は languages.ts と同じ値のまま（Kotlin、Nim、Raku は `text/plain`）。
- 2026-11-27（S4）**mount.yaml の tmpfs**: `/w` は 128m・nr_inodes=16k、`/tmp` は 256m・nr_inodes=16k（C# の obj/、Go と Crystal のビルドキャッシュ用）。
- 2026-11-27（S4）**smoke の言語ごとの違い**（Fortran と同じく、無いものは同等の処理で置き換える）:
  - Bash: 再帰は 10^3 段（関数呼び出しが深さに比例して遅くなり、10^4 段でも数十秒かかる）。threads はバックグラウンドの4サブシェル。
  - dc: threads は同じ計算を逐次に4回。再帰は 10^6 段のまま（マクロの再帰）。
  - Text: `cat Main.txt` なので、各ケースのファイルに期待出力をそのまま書く（標準入力は読まない）。
  - Crystal: 既定は1スレッドなので、threads は4つの fiber。
  - PyPy: 再帰は 5×10^5 段。1段に約 1.1 KB 使い、10^6 段は既定のメモリ上限（1,024,000 KB）を超える（Actions ではなく手元の amd64 エミュレーションで 5×10^5 段 555 MiB）。
  - Raku: 再帰は 10^5 段。10^6 段は手元のエミュレーションで約 4.8 秒かかり、smoke の TL（2 秒）に収まらない。
- 2026-11-27（S4）**手元での確認**: Mac の linux/amd64 エミュレーションでは go-judge が seccomp のフィルタを入れられない（`install seccomp in container init: invalid argument`）ので、デバッグのときだけ `-no-seccomp` を付けて起動する。時間の値は使わない。
- 2026-11-27（S4）**seccomp**: go-judge の既定（埋め込みの moby.yaml）は Docker の既定プロファイルより許可が少なく、Actions の smoke で Java（コンパイルで `Operation not permitted`）、C#（コンパイルが止まって 30 秒で TLE）、Crystal（`pthread_kill failed at suspend`）が落ちた（手元の `-no-seccomp` では通っていた）。moby.yaml の写しに、Docker の既定では許可されている `copy_file_range`、`sendfile`、`memfd_create`、`rt_sigqueueinfo`、`rt_tgsigqueueinfo`、`tkill` を足した images/sandbox/seccomp.yaml を、イメージの `ES_SECCOMP_CONF=/opt/seccomp.yaml` で読ませる。どの syscall が止められたかを調べるために、default_action を log にした `/opt/seccomp-audit.yaml` もイメージに入れ、images.yml の smoke が落ちたときはそれで動かし直して dmesg（type=1326）を Summary に出す。
- 2026-11-27（S7）**判定方式とジョブの種類**（ユーザーの要望）: インタラクティブ問題やコードテストを足しても作り直しにならないよう、worker の判定を「ジョブの種類（`Submission`、S10 の `CodeTest`）」「判定方式（`Batch`、S12 の `Interactive`、S10 の1回だけ実行する方式）」「判定用プログラム（checker、S12 の interactor。testlib でコンパイルしてキャッシュ）」「結果の書き先（`Reporter`）」に分ける。共通の流れは 準備 → コンパイル → 判定方式ごとの実行 → 書き先へ記録 → 後片付け。詳細設計 ②-8（第3版）。S7 では拡張点まで作り、インタラクティブの実装は新しい段階 **S12**（前提 S9。judge、backend、frontend）にする。S9 の切り替えは遅らせない。作業計画は第3版（S7 の書き換え、S10 への追記、S12 の追加）。
- 2026-11-27（S7）**インタラクティブの DB の案**（S12 で backend に足す）: `problems.judge_type`（既定 `batch`）と `problems.interactor_path`（checker と同じ source バケット）。
- 2026-11-27（S7）**要決定 D5（インタラクティブの判定の優先順位）**: 計画の案は「interactor が失敗（終了コード 3）なら IE、interactor が WA なら WA（提出の RE や TLE より優先）、それ以外で提出が異常終了していれば TLE / MLE / RE、どれでもなければ AC」。実機（Mac、`experiments/gojudge/requests/interactive_pipe_tle.json`）で、提出が TLE になると interactor は EOF を読んで WA で終わることが分かった。この案だと提出の TLE が WA になるので、詳細設計では「interactor の失敗 → IE、提出の TLE・MLE、interactor の WA、提出の RE、AC」の順を推奨にし、計画の案を代替として残した。S12 を始める前にユーザーが決める。
- 2026-11-27（S7）**testcase_results.score**: TLE、MLE、OLE、RE は 0、IE は NULL、それ以外は判定用プログラムの `MofeJudge::Score`（無ければ NULL）。旧ジャッジは TLE などのケースの score を集計で「無いもの」（None）として飛ばしていた（DB には文字列 `"NULL"` を bind していたので、入る値は MySQL の設定しだい）。そのため**集計が Min の問題では、TLE などのケースがあると点が 0 になる**（旧ジャッジは残りのケースの最小値）。Sum と Max は変わらない。
- 2026-11-27（S7）**実行の結果の順番**: go-judge が Nonzero Exit Status / Signalled / Dangerous Syscall を返しても、`max(time, runTime) > TL` なら TLE、メモリ超過なら MLE を先に見る（旧ジャッジの judging と同じ順。TLE → MLE → RE）。
- 2026-11-27（S7）**コンパイルの Output Limit Exceeded**: CE（「コンパイルの出力が上限を超えました」と出力を続ける）。Dangerous Syscall は CE（実行では RE、判定用プログラムでは IE）。
- 2026-11-27（S7）**採点の端の扱い**: 旧 scoring.rs と同じ。集計 None はケースの無い集合を満点とみなす。Sum / Max / Min は結果が初期値（Min は i64::MAX、ほかは 0）のままなら 0。結果の無いケースは「AC でない・score 無し」として扱う（旧ジャッジは panic）。
- 2026-11-27（S7）**lease を失ったときの止め方**: 計画の「`select!` で判定を打ち切る」ではなく、`/run` を呼ぶ前に中断の印を確かめる協調的な中断にした（`judge::runner::Cancel`）。`select!` で実行中の `/run` を捨てると、go-judge がその後に作った fileId（ユーザーの出力など）を知らないまま残し、`/dev/shm` を使い続けるため。打ち切りまでの遅れは実行中の `/run` 1回分（最長でコンパイルの 30 秒）。DB への書き込みはトークンで守られているので、遅れても結果は書かれない。worker を止めるとき（SIGTERM / Ctrl-C）も同じ印で中断し、やり直しに回す（abandon）。
- 2026-11-27（S7）**languages.toml の `[testlib]`**: 判定用プログラムのコンパイル（`source`、`compile`、`artifact`、`env`、`version`）。`version` の出力の1行目（`g++ (GCC) 15.3.0` など）を起動時に go-judge で取り、`checker_key` に混ぜる。worker のコードに `/opt/…` を書かないため。checker の実行は `./checker in.txt out.txt ans.txt`、制限は CPU 10 s、wall 20 s、メモリ 1 GiB、procLimit 1、stdout と stderr は 64 KB。
- 2026-11-27（S7）**compile_error**: stdout と stderr をつなげ、65,535 バイト（TEXT の上限）以内に文字の境目で切る。submissions は utf8mb3 なので、BMP の外の文字（絵文字など）は U+FFFD に置き換える。
- 2026-11-27（S7）**IE の提出の point**: IE と CE の最終結果は point 0（旧 scoring と同じ）。判定の途中で `Fatal`（言語が無い、checker の CE、GCS に無いなど）になったときは status だけ IE にし、point などは NULL のまま（S6 の IE と同じ）。
- 2026-11-27（S7）**worker の設定**: `[worker] image_tag`（`MOFE_WORKER_IMAGE_TAG`、既定 `dev`）と `languages`（`MOFE_WORKER_LANGUAGES`、既定 `/usr/local/share/mofe-judge/languages.toml`。worker のイメージに同梱する）。`slots` の既定は空で、そのときは `/sys/devices/system/cpu/cpu*/topology/thread_siblings_list` から物理コアごとに番号の小さい論理 CPU を1つ選び、コア 0 と同じ物理コアは除く（`MOFE_SLOTS=` の空文字も自動）。
- 2026-11-27（S7）**accepting**: heartbeat（30 秒ごと）で読み、slot はジョブを取る前にその値を見る（切り替えが効くまで最大 30 秒）。judge_workers の行が消えていれば登録し直す。登録し直しても accepting は残す（手で止めた worker を再起動しても止まったまま）。bench_ms は起動ごとに NULL に戻してから書く。
- 2026-11-27（S7）**キャッシュの evict**: 判定は読み取りロック、evict は書き込みロックを持つ。判定の後に他の slot が判定していなければ evict する（最短 60 秒おき）。判定が続いて合間が無いときは、10 分おきに書き込みロックを待って行う（そのあいだ新しい判定は始まらない）。
- 2026-11-27（S7）**起動時ベンチマーク**: `src/bench.cpp`（2×10^7 までのふるいと 10^8 回の xorshift）を cpp23 で1回コンパイルし、各 slot のコアで1回ずつ動かして、最大の `max(time, runTime)`（ms）を bench_ms に書く。失敗しても worker は止めない（NULL のまま）。中身を変えると過去の bench_ms と比べられなくなる。
- 2026-11-27（S7）**止め方**: SIGTERM か Ctrl-C で、新しいジョブを取らなくなり、判定中の提出は次の `/run` の前で中断してやり直しに回す（abandon。judge_attempts は数え続ける）。
- 2026-11-27（S7）**e2e**: `tools/e2e.sh`（compose の起動と後片付け）と `tools/e2e.py`（標準ライブラリだけ。DB は `docker compose exec mariadb`、GCS は fake-gcs の 4453 番）。ケースは `tests/e2e/cases.toml`。go-judge の `GET /file` も 5051 番で見て、fileId が残っていないことを確かめる。worker は `images/worker/Dockerfile`（rust:1-trixie でビルドし、debian:trixie-slim に languages.toml と一緒に置く。S9 の worker イメージの元）。e2e.yml は `SANDBOX=prod`（既定 `ghcr.io/mofecoder/mofe-judge-sandbox:sha-d184f42`、workflow_dispatch で変えられる）。worker.yml の integration に `--test db_judge` を足した。
- 2026-11-27（S7 の後のレビュー）**コンパイルの CPU 時間**: cpuLimit は `30 s × 実際に使うコアの数`、clockLimit は 30 s のまま。cpuLimit は全コアの CPU 時間の合計なので、30 s に固定すると compile_cores = 2 の言語（Kotlin、C#、Rust）が wall 約 15 s で TLE（CE）になっていた。コアを借りられずに1コアで動くときは 30 s。
- 2026-11-27（S7 の後のレビュー）**確保の UPDATE**: 回収 → WJ → WR の3つの UPDATE に分ける（WJ と WR はどちらも `WHERE status = ? … ORDER BY updated_at LIMIT 1`）。1つの文で `ORDER BY (status = 'WR'), updated_at` にすると index `[status, updated_at]` が使えず、判定待ちの行をすべて読んでロックしていた（別のトランザクションが WR の行をロックしていると、WJ を取る UPDATE も待つ。`tests/db_lease.rs` の `taking_wj_does_not_wait_for_locked_wr`）。デッドロック（1213）、ロック待ちのタイムアウト（1205）、確保の直後にリジャッジされて `load_acquired` が0行のときは、その回は取れなかったものとしてやり直す（1回の acquire で3回まで。それでも取れなければ Empty）。`load_acquired` のロックの競合は同じトークンで読み直す。上限を超えて IE にする UPDATE にも `deleted_at IS NULL` を付けた。
- 2026-11-27（S7 の後のレビュー）**collector の上限を超えたとき**: 実験（`experiments/gojudge/run.sh` の 2b、Mac）で、collector の `max` を超えてもプロセスは止められず最後まで動き、出力は `max` + 1 バイトで切れ、`fileError` に `CollectSizeExceeded` とその名前が出ることを確かめた。status が Output Limit Exceeded になるのは終了コードが 0 のときだけで、成果物の fileId も返る。これに合わせて次のようにした。
  - **コンパイル**: stdout と stderr の collector（64 KiB）に `pipe: true` を付ける。Output Limit Exceeded でも終了コードが 0 で成果物がそろっていれば成功とする（`-Wall -Wextra` の警告が 64 KiB を超えても CE にしない）。成果物が欠けていれば今までどおり CE。判定用プログラムのコンパイルも同じ collector。
  - **実行の stderr**: 上限は 4 KiB のまま、collector に `pipe: true` を付ける。stderr だけが上限を超えた Output Limit Exceeded は正常終了として扱う（stdout も超えていれば OLE）。stderr は判定に使わないので、旧ジャッジと同じく stderr にいくら書いても結果は変わらない（A1〜A6 に変化は足さない）。
  - `pipe: true` にする理由: `pipe` の無い collector はサンドボックスの中のファイルに全部書かれ、書いた量がメモリに数えられ（stderr に 100 MiB 書くと memory 約 101 MB）、約 128 MiB で書けなくなる（tmpfs の `/w` 128m と同じ大きさなので、そこに置かれているとみられる）。`pipe: true` なら go-judge が `max` までだけ残して捨てるので、stderr に 300 MiB 書いても memory は約 0.7 MB で、終了コードは 0。stdout は copyOutCached するのでファイルのまま（64 MiB の上限は D2 のとおり）。
- 2026-11-27（S7 の後のレビュー）**テストケースの古い generation**: sync_testcases では消さず、evict（書き込みロックのとき）で、同じ `<name>.<in|out>` のうち generation がいちばん大きいもの以外を消す。sync_testcases は判定の読み取りロックの中で動くので、判定中にテストケースを差し替えると、同じ問題を判定している別の slot が使っている古い版を消すことがあった。
- 2026-11-28（S7 の後のレビュー）**本番 DB とテスト DB**: 本番の DB は **MariaDB 10.0.19**（ユーザーが `SELECT VERSION()` で確かめた値は `10.0.19-MariaDB-log`）。テスト DB（compose.test.yaml、compose.e2e.yaml）は 11.8 から `mariadb:10.0`（10.0.38）に替えた。10.0.19 のイメージは manifest v1 で、今の Docker では pull できないため、10.0 系の最後の版にした。amd64 だけなので Mac ではエミュレーションで動く。古いイメージなので、env は `MYSQL_ROOT_PASSWORD` / `MYSQL_DATABASE` を使う。healthcheck.sh が無いので、healthcheck は TCP での `mysql -e 'SELECT 1'` にした。e2e.py のクライアントも `mysql` にした。
  - schema: backend の開発 DB は mysql:8.0 のままなので、`tools/dump-schema.sh` で次の2つを置き換える。照合順序の置き換え（`utf8mb4_0900_ai_ci` → `utf8mb4_unicode_ci`）は MariaDB に無い照合順序のため（今のダンプには該当が無い）。もう1つは utf8mb4 のテーブル（`judge_workers`、active_storage など）を `ROW_FORMAT=DYNAMIC` にすること。サーバは `--innodb-large-prefix=ON --innodb-file-format=Barracuda` で起動する。10.0 の既定（COMPACT）では index が 767 バイトまでで、`varchar(255)` の utf8mb4 に index があると schema.sql を読み込めない（ERROR 1071）。worker が読み書きする submissions、testcase_results、testcases、testcase_sets、testcase_testcase_sets、problems は utf8mb3 で、該当しない。
  - 確かめたこと: 10.0.38 で db_lease、db_judge、storage_gcs、e2e が通る（`NOW(6)`、`UPDATE … ORDER BY … LIMIT`、`FOR UPDATE`、found_rows、ロックの競合のテストを含む）。`.sqlx/` は 10.0 で作り直した。11.8 との違いは列の照合順序の番号（接続の既定の違い）だけで、Rust の型は同じ。
  - **S9 で確かめること**: (1) 本番の実際のテーブル定義（S5 の migration で足す `judge_workers` と列が 10.0 で作れるか。本番の `SHOW CREATE TABLE` があれば、テストの schema を本番に合わせられる）。(2) TLS。sqlx は `ssl-mode` が既定の PREFERRED のとき、サーバが TLS に対応していれば必ず TLS にし、ハンドシェイクに失敗しても平文に戻らない。rustls は TLS 1.2 以上だけなので、本番の 10.0.19 が `have_ssl = YES` で TLS 1.2 に対応していなければ接続できない。そのときは `MOFE_DB_URL` に `?ssl-mode=disabled` を付ける（DB が同じホストか内部のネットワークにある場合）。
- 2026-11-28（S7b）**デバッグ提出と出力の保存**（ユーザーの要望）: 新しい段階 **S7b**（S7 と S8 の間。S8〜S12 の番号は変えない。前提 S5、S6、S7。judge、backend、frontend）。作業計画 第4版、詳細設計 第4版（②-8 の「出力の保存（Capture）」）。
  - **対象者**: backend の `Api::ProblemPolicy#admin_or_writer?` に当たる人（contest admin、問題の writer、承認済みの tester、official_mode のコンテストの writer / tester）。出力を見られるのも同じ範囲（提出者本人に限らない）。
  - **何を保存するか**は提出の列 `submissions.output_capture`（string limit 16、NULL 可）で決める。worker は役割を知らず、この列の値だけに従う。Rails が提出時に値を決める。`NULL` は保存しない（通常の提出）、`all` は提出と判定用プログラムの全ストリーム（デバッグ提出）。将来の `user`（提出の stdout / stderr だけを一般のユーザーにも見せる）は、worker は値の解釈を1つ、Rails は見せる相手の policy を1つ足すだけにする。worker は未知の値なら保存せず warn を出す。出力バケットが設定されていなければ常に保存しない。
  - **ストリーム名**（固定）: `user_stdout`、`user_stderr`、`checker_stdout`、`checker_stderr`。S12 で `interactor_stdout`、`interactor_stderr` を足す。
  - **testcase_results.outputs**（json、NULL 可）: `{"prefix":"<submission_id>/<judge_token>/<testcase_id>/","streams":{"user_stdout":{"size":1234,"saved":1234,"truncated":false},"user_stderr":{"size":null,"saved":1048576,"truncated":true},"checker_stderr":{"size":null,"saved":null,"truncated":false,"error":"upload"}}}`。`size` は元の大きさ（分かるときだけ。stdout は go-judge の file の Content-Length、collector で受け取ったものは切れていなければ受け取った長さ）、`saved` は保存したバイト数、`truncated` は先頭だけ保存したか。実行されなかった checker のストリームは載せない。backend の migration は新しいファイル `db/migrate/<ts>_add_output_capture.rb`（`Migration[8.1]`。S5 のファイルは直さない）。
  - **保存先**: 新しい GCS バケット（既定名 `mofe-judge-output`、設定で変えられる）。Uniform bucket-level access、公開アクセスの防止、既存のバケットと同じリージョン。lifecycle は `{"rule":[{"action":{"type":"Delete"},"condition":{"age":3}}]}`（3日で消す）。GCS の削除は最大1日ほど遅れるので、backend は `testcase_results.created_at + 3日` を過ぎたものを期限切れとして扱い、GCS に残っていても見せない（410）。
  - **オブジェクト名**: `<submission_id>/<judge_token>/<testcase_id>/<stream>`。判定トークンを入れるので、リジャッジや lease 切れの古い試行と混ざらない（古い試行のものは誰からも参照されず、3日で消える）。
  - **IAM**: worker のサービスアカウントに `roles/storage.objectCreator`、backend のサービスアカウントに `roles/storage.objectViewer`（どちらもこのバケットだけ）。バケットの作成、IAM、lifecycle はユーザーが本番の認証で行う（コマンドは S9 で deploy.md に書く）。
  - **保存の上限**: ストリーム1つにつき 1 MiB（`[output] max_bytes`、`MOFE_OUTPUT_MAX_BYTES`）。超えたら先頭だけ保存し、画面に「途中まで」と出す。
  - **実行の stderr**: 計画では「4 KiB を超えると OLE になるので、全提出の上限を 64 MiB に上げて copyOutCached で受け取る（A7）」としていたが、S7 の後のレビュー（collector に `pipe: true`）で OLE にはならなくなっていた。そのため全提出の上限は 4 KiB のまま変えず（A7 は足さない。/dev/shm の使用量も変わらない）、**`output_capture` に `user_stderr` が含まれる提出だけ**、stderr の collector の `max` を `max_bytes` にし、今までどおり `copyOut` で受け取る（ユーザーの決定、2026-11-28）。`fileError` に `CollectSizeExceeded` が出たら `truncated: true`、`size: null`。
  - **提出の stdout**: 今までどおり copyOutCached（64 MiB）。保存するときは fileId を消す前に `Client::get_file_head(id, max_bytes)`（`GET /file/:id` をストリームで読み、`max_bytes` で打ち切る。Content-Length を `size` にする）で先頭を取る。checker の stdout / stderr は手元にある 64 KiB を使う。
  - **保存は判定に影響させない**: 取れなくても、アップロードできなくても status は同じ。アップロードは GCS と同じ再試行（5xx / 429 / 通信エラー、最大3回）をして、それでも失敗したストリームは `"error":"upload"` を書いて続ける。アップロードしてから、`testcase_results` の INSERT（outputs の JSON 付き）をトークンを確かめる UPDATE と同じトランザクションで行う（今の形のまま）。
  - **worker の設定**: `[gcs] output_bucket`（`MOFE_GCS_OUTPUT_BUCKET`、既定は空＝保存しない）、`[output] max_bytes`（既定 1 MiB）。
  - **S6 の「GCS のクライアント」の追記**: list と get の読み取りだけ、としていたのに、S7b で upload（`POST /upload/storage/v1/b/<bucket>/o?uploadType=media&name=…`）を1つ足す。トークンの scope は `devstorage.read_write` にする。保存先は `src/storage/outputs.rs` の `OutputStore` にまとめ、R2 などに替えるときはここだけ直す。`tests/schema/schema.sql` は S7b の migration の後に作り直す。
  - **backend**: 提出の API で `params[:debug]` が真なら `admin_or_writer?` を確かめ（違えば 403）、`output_capture = 'all'`。`Api::SubmissionPolicy#output_streams`（見られるストリームの一覧）。出力の API `GET /api/contests/:contest_slug/submissions/:id/testcase_results/:testcase_result_id/outputs/:stream`（`text/plain` でバイトのまま。`?download=1` で attachment。許可が無ければ 403、未知・未保存は 404、期限切れか GCS に無ければ 410）。順位表は `output_capture` がある提出を明示的に除く（writer の提出を除く条件は同じ問題の writer だけなので、念のため）。リジャッジは変えない（`output_capture` は残るので、新しい試行も保存される）。
  - **frontend のブランチ**: 計画では S8 で作る予定だった `feature/go-judge` を、S7b で master から作る（デバッグ提出のチェックボックスと出力の表示のため）。S8 の作業の `git switch -c feature/go-judge` は消す。
  - **S5 の先行デプロイの注記**: S7b の migration も旧ジャッジと共存できる（旧ジャッジは新しい列を読み書きしない）。ただし旧ジャッジは出力を保存しないので、デバッグのチェックボックスは S9 で新しい worker に切り替えるまで出さない。
- 2026-11-28（S7b）**go-judge の実機確認から決めたこと**（gojudge-facts.md の「デバッグ提出の出力の保存」）:
  - 異常終了（TLE、RE、MLE、OLE）でも stdout の fileId と stderr は返るので、判定の status によらず保存する。checker を動かさなかったケースは checker のストリームを載せない（設計どおり）。
  - collector は `max` + 1 バイトまで返すので、保存は `max_bytes` で切る。stdout が上限（64 MiB）を超えた OLE のときのファイルと Content-Length は `max` + 1 なので、`user_stdout` の `size` は null にする（元の大きさは分からない）。
  - copyOut（JSON の文字列）で受け取る `user_stderr`、`checker_stdout`、`checker_stderr` は、UTF-8 でないバイトが U+FFFD に置き換わったもの。`user_stdout` だけは `GET /file` でバイトのまま。画面で見る用途なので、このまま受け入れる（バイトのまま要るようになったら、stderr も copyOutCached にして `GET /file` で読む）。
- 2026-11-28（S7b）**変更: testcase_results.outputs は text**: 設計では json 型としていたが、本番の DB（MariaDB 10.0.19）には json 型が無い（MariaDB 10.2.7 から。それより前の版では migration が失敗する）。`text`（NULL 可）に JSON の文字列を入れる。Rails は読むときに `JSON.parse` する。backend の migration は `db/migrate/20261128120000_add_output_capture.rb`。
- 2026-11-28（S7b）**outputs の error の値**: 設計の `"upload"`（保存できなかった）に加えて、`"capture"`（go-judge から取り出せなかった。`GET /file` の失敗など）を足した。どちらも `saved` は null で、画面では「保存できなかった」と出す。
- 2026-11-28（S7b）**backend と frontend で計画から変えたこと・補ったこと**:
  - GCS のクライアントの関数名は `get_judge_output(name)`（計画では `get_output`。テストケースの出力を読む `get_output(uuid, name)` が既にあるため）。出力のバケットは `skip_lookup: true` で開き、起動時に GCS を見ない。
  - API の `outputs` は `{ expired, streams: [{ stream, size, saved, truncated, error }] }` で、ストリームは配列にした（frontend がレスポンスのキーを camelCase に変えるので、`user_stdout` をキーにすると `userStdout` になる）。`prefix` は返さない。
  - デバッグ提出のチェックボックスは、frontend の runtimeConfig `debugSubmission`（`NUXT_PUBLIC_DEBUG_SUBMISSION`、既定 false）が true のときだけ出す。S9 で新しい worker に切り替えるときに true にする（旧ジャッジは出力を保存しないため。S5 の先行デプロイの注記のとおり）。
  - チェックボックスを出す条件（frontend）は「その課題が writtenTasks にある（role を問わない）か contest.isAdmin」。writtenTasks には未承認の tester も入るが、その人の提出は backend が 403 にして、フォームにメッセージを出す。
  - backend に開発用の `MOFE_GCS_ENDPOINT` を足した（あれば認証なしでそこにつなぐ。fake-gcs-server で手元の提出から表示まで確かめるため）。開発環境の backend は本番と同じ credentials で本番のバケットにつながるので、手元で提出を試すときは必ず使う。
- 2026-11-28（S7c）**通知**（ユーザーの要望）: 新しい段階 **S7c**（S7b の後、S8 の前。judge だけ）。提出が IE になったとき、判定待ちが詰まったとき、judge が落ちた・固まったときに Discord で知らせる。詳細設計 ②-9（第4版）。
  - **検討した方式と結論**:

    | 方式 | 長所 | 短所 | 結論 |
    |---|---|---|---|
    | worker から Discord の webhook に直接 | 依存が増えない。無料。文面を自由に決められる | 集約と送信回数の制限への対応を自前で書く。worker が落ちると送れない | IE と詰まりの通知に採用 |
    | Sentry（＋アラートで Discord） | 集約、スタックトレース、panic も拾える | 無料枠の上限。Discord 連携が使えるプランかの確認が要る。依存が大きい | 採用しない |
    | backend の定期処理から | worker に手を入れない | backend に cron の仕組みが無い（solid_queue も whenever も無い）。新しく作る必要がある | 採用しない |
    | Healthchecks.io（push 型） | worker が完全に止まっても気づける。無料で 20 チェック。Discord 連携がある | 外部サービスへの依存 | 停止の検知に採用 |
    | Uptime Kuma を自分でホスト | 外部に依存しない | judge サーバとは別に、常に動いている置き場所が要る | 採用しない |
    | Sentry Crons | Sentry とまとめられる | Sentry を使わないので意味が無い | 採用しない |
  - **通知する出来事**: 提出が IE になった、判定待ちの詰まり。worker の起動・停止と、やり直しが続くことは通知しない。IE は次の3か所で送る: `pipeline::finish` の `Fatal`（言語が無い、checker の CE、GCS に無いなど）、`acquire` の `GaveUp`（やり直しの上限）、最終結果が IE（checker の終了コード 3 など）。文面には提出 ID、問題 ID、worker_id、理由と、提出の画面へのリンク（`site_url` から作る）を入れる。
  - **送り方**（`src/notify/`）: `Notifier` は mpsc のキューと送信タスク。最初の1件はすぐ送り、その後 60 秒のあいだに来たものは1通にまとめる（「ほか N 件」）。キューがあふれたら捨てて件数だけ数える。Discord には `content` を POST し、2,000 文字で切る。HTTP 429 なら `retry_after` だけ待ち、5xx は2回までやり直す。送れなくても判定には影響させない（ログだけ）。
  - **判定待ちの詰まり**: heartbeat（30 秒ごと）のときに確かめる。judge_workers のうち heartbeat_at が 90 秒以内で id がいちばん小さい worker だけが確かめる（複数台で同じ通知を送らないため。DB の変更は不要）。`status = 'WJ' AND judge_token IS NULL AND deleted_at IS NULL` のうちいちばん古い updated_at が `queue_stall_minutes`（既定 5 分）を超えたら通知する。詰まりが続くあいだは 30 分おきに送り直し、解消したら1回だけ「解消」を送る。状態は worker のメモリに持つ。WR（リジャッジ）は数えない（大量のリジャッジでは鳴らさない）。判定は純粋関数にする。
  - **停止の検知**: Healthchecks.io。heartbeat のたびに、DB への heartbeat の書き込みと go-judge の `/version` の両方が成功したときだけ `GET <healthcheck_url>` を送る。失敗しても何もしない（ping が途切れることが通知になる）。Healthchecks.io の設定は period 1 分、grace 3 分（S9 で deploy.md に書く）。Discord への連携は Healthchecks.io の画面で設定する。SIGTERM で止めるときは何も送らない（デプロイのときは Healthchecks.io でチェックを一時停止する。手順は S9 で cutover.md に書く）。
  - **設定**: `[notify] discord_webhook`（`MOFE_NOTIFY_DISCORD_WEBHOOK`）、`healthcheck_url`（`MOFE_NOTIFY_HEALTHCHECK_URL`。サーバ1台に1つ）、`site_url`（例 `https://mofecoder.com`）、`queue_stall_minutes`（既定 5）。どれも空なら、その通知はしない。webhook の URL は秘密情報として `/etc/mofe-judge/worker.toml` に置き、Config の Debug では伏せる。
  - **後の段階への追記**: S9 で本番用の Discord のチャンネルと webhook、サーバごとの Healthchecks.io のチェックを用意する（ユーザーが行う）。shadow モードは通知も ping もしない。cutover.md の「24 時間 IE が0件」は Discord の通知で見る。S10 でコードテストの IE も同じ `Notifier` で通知する（文面の種類を1つ足す）。判定待ちの詰まりにコードテストは含めない。
- 2026-11-28（S7c）**実装で決めたこと・補ったこと**:
  - **設定**: `[notify]` の4つに加えて、環境変数 `MOFE_NOTIFY_SITE_URL`、`MOFE_NOTIFY_QUEUE_STALL_MINUTES`。Config の Debug では `discord_webhook` と `healthcheck_url` の両方を `***` に伏せる（ping の URL も、知っていれば ping を送れるため）。
  - **リンク**: `<site_url>/contests/<slug>/submissions/<id>`（frontend の `pages/contests/[contestName]/submissions/[id].vue`）。slug は通知のときに `problems.contest_id` から引く。コンテストに属さない問題か `site_url` が空ならリンクを付けない。
  - **Discord**: `allowed_mentions: {"parse": []}` でメンションを無効にする（`lang` は Rails で検証されず、理由の文に入りうるため）。429 は `retry_after`（本文、無ければ `Retry-After`、無ければ 1 秒）を最大 60 秒まで待ち、5 回まで。理由の文は1行（改行は ` / `）、300 文字で切り、バッククォートは `'` にする。1通に詳しく書くのは 10 件まで（残りは「ほか N 件」）。
  - **最終結果が IE の理由**: IE になったテストケースの名前（5 件まで）。checker の stderr は worker のログにある。
  - **GaveUp**: `AcquireOutcome::GaveUp` に `problem_id` と `attempts` を足した（通知の文に使う）。
  - **lease を失っていたときは通知しない**: `pipeline::finish` で、Fatal の IE の書き込み（と Retry の abandon）が0行（リジャッジや削除の後）なら `JobOutcome::LostLease` を返す。IE は書いていないので通知もしない（前は InternalError / Abandoned を返していた）。
  - **詰まりの判定**: 「超えた」は閾値より真に長いとき（ちょうど 5 分は詰まりとしない）。待ち時間は DB の時刻（`TIMESTAMPDIFF(SECOND, MIN(updated_at), NOW(6))`）。確かめる役でなくなったら状態を捨てる（「解消」は送らない。次の役が改めて確かめる）。「解消」の文には、最初に知らせてからの時間を書く。
  - **ping**: heartbeat の最初の1回は起動の 30 秒後なので、起動してすぐには ping しない。止める合図の後は heartbeat の DB の書き込みが済んでも ping しない。
  - **止めるとき**: まとめている途中の通知は、止める前に最大 10 秒待って送る（`Notifier::flush`）。
  - **変更: e2e の webhook**: 計画では「e2e.py に webhook を受ける HTTP サーバを立て、worker から `host.docker.internal`（Linux は `extra_hosts: host-gateway`）に向ける」としていたが、compose の `webhook` サービス（`python:3.13-alpine` で `tools/e2e.py webhook`）にした。Linux の CI ではホスト側で 0.0.0.0 に bind する必要があり、Mac と分けずに済ませるため。verify は公開したポート（`E2E_WEBHOOK_PORT`、既定 4460）の `GET /received` で、届いた通知と ping の回数を読む。
- 2026-11-28（S7c）**変更: Discord の通知は Embed**（ユーザーの要望「適切に Markdown や Embed で装飾する。やりすぎない」）: はじめは content の文だけだったのを、通知1件を Embed 1つにした。IE は赤（title「IE: 提出 N」、title のリンクが提出の画面、理由は改行を残したコードブロックで 400 文字まで、field「問題」、footer に worker_id）、詰まりは橙（いちばん古い提出の待ち時間、field「判定待ち N 件」、footer に「リジャッジ（WR）は数えない」）、解消は緑。content は1行の要約（「🔴 **IE**: 提出 N」「🔴 **IE**: N 件」「⏳ **判定待ちが詰まっている**」など。スマートフォンの通知に出る）。1通の Embed は 10 個まで、合計 6,000 文字まで（Discord の上限）で、超えたぶんは content の「…ほか N 件」。理由の中の ``` は ''' にする（コードブロックを閉じないように）。前の「1行にして ` / ` でつなぐ」「バッククォートは ' にする」「詳しく書くのは 10 件まで」はこれで置き換える。
