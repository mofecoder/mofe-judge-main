# go-judge 移行の確定事項

話題ごとに、今有効な決定だけを書く。計画（https://claude.ai/artifact/EVmcFLHE92hJwVq6SuGj4t）と食い違うときはこのファイルを正とする。
経緯、比較表、置き換わった決定は記録の Artifact（https://claude.ai/artifact/NkX2EGyhq8SCVBUkDNiwBm）の decisions.md の全文にある。
本文の（S4）などは決めた段階（記録として残す）。コードのコメントは「decisions.md の「インフラ」」のように見出しで参照するので、見出しには段階を付けない。

## 前提
- **D1 ジャッジ途中の状態の書き換え**: 続ける。ジャッジ中かどうかはジャッジトークンで判断する（Rails の順位表の条件を2か所変えた。S5）。
- **D2 出力の上限**: 64 MiB。
- **D3 checker の終了コード 3**: IE にし、checker の stderr をログに残す。
- **D4 実行時間**: CPU 時間と wall 時間の大きいほうで判定・表示する。clockLimit は TL + 1 s。
- **D5 インタラクティブの結果の優先順位**（ユーザーの決定、2026-12-02）: interactor の失敗（終了コード 3、異常終了、タイムアウト）→ IE、提出の TLE / MLE、interactor の WA（QLE / OLE を含む）、提出の RE、AC（点数は interactor の tout から）。詳細は「インタラクティブ」。

受け入れた挙動の変化（S9c の shadow 比較で、差分がこれで説明できるかを見る）:

| | 今（isolate） | go-judge 移行後 |
|---|---|---|
| A1 | 実行時にコンテナのコアをすべて使え、プロセス数にも上限がない | 1コアに固定（cpuSetLimit）。プロセス数の上限は 32（言語ごとに変更可）。並列化で速くする解答は遅くなる |
| A2 | 出力の上限は 200 MB | 64 MiB（D2） |
| A3 | checker の終了コード 3 は WA | IE（D3） |
| A4 | コンパイルがタイムアウトすると IE | CE |
| A5 | 同じ提出のテストケース間で、/judge と /root に書いたファイルが残る | 実行ごとに空の作業ディレクトリになる |
| A6 | コンパイルはサンドボックスの外で動き、ネットワークも使える | ネットワークは使えない。C# などは依存をイメージに事前に入れておく |
| A7 | 言語は 2024 年のバージョン（alias の当時の名前） | 最新バージョン（S4）。GCC 12.2 → 16.2（C++、C、Fortran）、CPython 3.12 → 3.15、PyPy 3.10-7.3 → 3.12-8.0、Java 17 → 27、Kotlin 2.0 → 2.4、Go 1.22 → 1.27、.NET 8 → 11、Rust 1.79 → 1.100.1、Ruby 3.3 → 4.0、Nim 2.0 → 2.4、Crystal 1.12 → 1.22、Perl 5.36 → 5.44、Raku 2022.12 → 2026.11、Bash 5.2.15 → 5.2.37、cat 9.1 → 9.7。dc だけ同じ。CE になる、消えた標準ライブラリや crate のバージョンで動かない、未定義動作の結果が変わる、などで結果が変わる（S9a） |

ほかに結果が変わりうるもの: 集計が Min の問題（「ジャッジ」の score と Min）。

- **A7 の影響の範囲**（S9a）: 並行運用中（段階 2〜3）は旧ジャッジの言語を旧ジャッジがジャッジするので、利用者には見えない。段階 4 で `legacy_judge = false` にした後、旧 innerName の提出をリジャッジすると新しいコンパイラでジャッジされる（S8 の決定）。shadow 比較の A7 の件数は、その影響の大きさとして言語ごとに PROGRESS.md に残す。
- **shadow の差分の分け方**（S9a、S9b。`mofe-judge-worker shadow-report` の `classify`（`src/shadow/report.rs`）がこの順で分ける）: 比べるのは最終の status と point（時間は言語ごとの比を出すだけで差分に数えない）。point の NULL は 0 とみなし、CE どうしは point によらず一致（旧ジャッジも CE で point = 0 を書く）。
  - **比べない（件数だけ数える）**: DB の status が IE、WJ、WR、CP、WIP の提出（旧ジャッジがジャッジし終えていないか失敗した。A4 もここに入る）。lang が旧言語か未知の値の提出（新しい worker では IE になるのが仕様）。**旧ジャッジの testcase_results の testcase_id の集合と、今のテストケース（削除されていないもの）の id の集合が違う提出**（S9b、`testcases_changed`。テストケースを足したり消したりした後の提出は比べられない。CE の提出は testcase_results が無いので比べる）。
  - **実行環境（A1〜A6、score と Min）**: 片方だけ TLE で、もう一方の時間が TL の 1/2 以上（A1、時間の境目）。新が OLE（A2）。旧が WA で新が IE、IE の理由が checker の終了コード 3（A3。新のケースの IE は checker の結果だけなので、新のケースに IE があれば A3 とみなす。S9b）。status が同じで point だけ違い、問題に集計が Min の集合があり、TLE / MLE / OLE / RE のケースがある（score と Min）。
  - **言語のバージョン（A7）**: CE かどうかが変わった（旧が CE で新が CE 以外、またはその逆。C# の依存（A6）もここに数える）。言語ごとに数える。
  - **それ以外**: 上のどれにも当たらない差分。S9c の完了の条件は「それ以外が 0 件」。原因を調べ、直すか、受け入れるなら提出 ID と分類と理由を受け入れのリスト（`docs/go-judge/shadow-accepted.toml`。下の S9b）に書いて、その分類に数える（例: 未定義動作で AC → WA になった提出を A7 に）。A5（テストケース間のファイル）は自動では見分けないので、ここに出たものを調べて受け入れる。

## 言語
- **languages.toml のフィールド**（S2、S4、S7）: `key`、`name`、`mime`、`source`（ファイル名。active でなければ省略可）、`compile`（args の配列。無ければインタプリタ言語）、`artifacts`（copyOutCached する成果物）、`run`、`env`、`run_env`（実行だけに env の後から重ねる `KEY=VALUE`。2026-12-13）、`template`（テンプレートのディレクトリ）、`proc_limit`、`compile_cores`（デフォルト 1。Rust、C#、Kotlin は 2）、`active`、`aliases`（`{ lang, name }` の配列。S8。active な言語の alias は旧ジャッジの `compile_command`、`run_command`、`libraries` も持つ。下の S8b）、`libraries`（HTML。languages.ts と同じ）。判定用プログラムは `[testlib]`（`source`、`compile`、`artifact`、`env`、`version`）。
- **key と aliases**（S2、S8）: key は `cpp23`、`python` のような短い名前。旧 innerName（`cpp23_gcc:12.2.0` など）は aliases に `{ lang = "cpp23_gcc:12.2.0", name = "C++23 (g++ 12.2.0)" }` の形で入れる。`name` は当時の表示名（languages.ts の name）で、過去の提出の画面の言語名を変えないため。worker は alias の提出も今の言語でジャッジする（リジャッジすると今のコンパイラになるが、表示は当時の名前のまま）。
- **言語一覧の受け渡し**（S8）: `cargo run -- languages export-json languages.json` で作った `languages.json` をコミットし（worker.yml の check が再生成して `diff` する）、`tools/sync-languages.sh <backend のパス>` で backend の `config/languages.json` にコピーする。項目は key、name、mime、active、libraries、aliases（`{ lang, name, compile_command, run_command, libraries }`。後の 3 つは旧ジャッジの項目用で、無ければ null と空文字列）、`compile_command`、`run_command`（/languages のページ用。args を空白でつなぎ、`["/bin/sh", "-c", script, …]` はスクリプトの部分だけ。無ければ null）。backend は `config/initializers/languages.rb` で読み、`Language`（`app/models/language.rb`）と `GET /api/languages`（認証なし、旧言語を含む全件）。frontend は `useLanguages()`（`findLanguage(lang)` は key か alias で引き、alias なら当時の名前）。
- **提出の lang**（S8、ユーザーの決定）: active な言語の **key だけ**を受け付け、それ以外（alias、旧言語、未知、空）は 422「この言語では提出できません。」。そのため **S8 以降の backend は、旧 innerName を送る今の本番の frontend と組めない**（S5 の先行デプロイをするなら backend の cfdee44 までにする。S9 では backend と frontend を同時にデプロイする）。切り替えの直後に古いページを開いたままの人の提出も 422 になる（読み込み直せば直る）。frontend は localStorage の旧 innerName を alias で引いて今の言語を選ぶ。**S8b で緩めた**: `MOFE_JUDGE_LANGUAGES` が `old`（デフォルト）か `both` なら旧 innerName は旧ジャッジの項目の key として受け付けるので、今の本番の frontend とも組める（同時にデプロイしなくてよい）。
- **cs_mono6 の名前**（S8）: languages.ts に `cs_mono6` が2回（「C# Mono (6.10.0)」と「C# (Mono 6.8.0)」）あり、旧 frontend は後勝ちで「C# (Mono 6.8.0)」と表示していたので、languages.toml もそれにした。
- **旧言語**（S4）: languages.ts の isOutdated の項目（重複を除いて 45 件）を `active = false` で入れる。key は旧 innerName、name と mime だけ。`perl:5.36.0` は今の Perl の alias。**リジャッジで旧言語を今の言語に読み替えない**（コンパイラのバージョンが変わると結果が変わりうるため）。
- **mime**（S4）: エディタの mode は languages.ts と同じ値（Kotlin、Nim、Raku は `text/plain`）。
- **env**（S2）: デフォルトは `PATH=/usr/bin:/bin`、`HOME=/w`。`env` で同じ KEY を上書き・追加する。キャッシュ類（`DOTNET_CLI_HOME`、`GOCACHE` など）も `/w` か `/tmp` の下にする。
- **実行コマンドのプレースホルダー**（2026-12-13、memory-limit-judge.md）: `run` の各引数と `run_env` の値でだけ `{mem_max_mib}`（実行のメモリ上限 ÷ 1 MiB の十進。既定の 1024 MB では 1000）と `{mem_max_bytes_hex}`（バイト数の小文字 16 進、`0x` なし。既定では `3e800000`）を使える。`request::run` が `RunLimits.memory_limit` から 1 回だけ展開する（通常、インタラクティブの提出側、リジャッジ、shadow、コードテスト、smoke、起動ベンチが同じ経路。引数の再分割や言語ごとの分岐はしない）。文字の `{` は `{{`（シェルの `${var}` は `${{var}`）、`}` 単体はそのまま、`{{` の結果は再展開しない。未知の名前、閉じ忘れ、空のトークン、run_env の書式違反は読み込みと `languages check` で言語とフィールド名付きで拒否する。compile、env、template、`[testlib]` では `{mem_…` を拒否する（展開しない場所なので、シェルの構文はそのまま書ける）。実行の env は `BASE_ENV` → `env` → `run_env` の順に重ね、コンパイルは `env` まで（`dotnet publish` に実行の値を渡さない）。`/languages` と languages.json の `run_command` は未展開のまま（`-Xmx{mem_max_mib}m`）、run_env は出さない。
- **ヒープの上限を問題のメモリ上限に合わせる**（2026-12-13）: 既定ヒープがホストの RAM で変わる（sandbox の mount.yaml は /sys/fs/cgroup を明示的にマウントしていないので、ランタイムがコンテナの上限を見ない可能性がある）のを避ける。Java と Kotlin は `java -Xms64m -Xmx{mem_max_mib}m -Xss512m -XX:+UseSerialGC -jar Main.jar`（初期ヒープは全上限で 64 MiB）、JavaScript と TypeScript は `node --max-old-space-size={mem_max_mib} --stack-size=262144 Main.js`、C# は `run_env = ["DOTNET_GCHeapHardLimit={mem_max_bytes_hex}"]`（実行は `./Main` のまま）。対象はヒープと GC の管理領域だけで、プロセス全体の制限と MLE の判定は go-judge と status.rs のまま（ランタイムの OOM を一律に MLE にしない）。既定の 1024 MB でも GC や時間は変わりうる（互換性の対象は従来のバイト上限で、全提出の判定の一致は保証しない）。実測は smoke の heap ケース（deploy.md の 12）。
- **template**（S4）: テンプレートはサンドボックスのイメージの中にあり worker から読めないので copyIn しない。コンパイルを `["/bin/sh", "-c", "cp -a \"$0\"/. . && exec \"$@\"", <template>, <compile...>]` に包む（`src/lang/request.rs` の `compile_args`）。
- **バージョン**（S4）: 言語もライブラリも最新バージョンにする（ユーザーの決定）。バージョンはすべて `images/sandbox/Dockerfile` の ARG にある（2026-11-27 に調べた表は記録の Artifact）。置き場所は `/opt/<言語>`（`/opt/gcc`、`/opt/python`、`/opt/ac-library`、`/opt/testlib` など）。
- **言語ごとの注意**:
  - PyPy（S4）: numpy は外す。numpy 2.5.5 は PyPy 3.12-v8.0.1 向けの wheel が無く、ソースからのビルドも `pythoncapi_compat.h` の `PyFrame_GetCode` などが PyPy の宣言と衝突して失敗する。
  - Rust（S4）: cargo ではなく `rustc @/opt/rust-deps/args -C linker=/opt/gcc/bin/gcc Main.rs -o Main`。引数ファイルは `images/sandbox/rust/gen-args.py` が `cargo build -v` のログの `--extern` から作る。最適化は `-O -C codegen-units=1`。
  - Ruby（S4）: YJIT（`ruby --yjit`）。`RUBY_THREAD_VM_STACK_SIZE` は 1 GiB（予約だけで、使ったぶんしかメモリに数えない）。
  - Perl（S4）: `-Dusethreads` なしでビルドする（全体が遅くなるため）。
  - .NET（S4）: ICU を入れず `DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1`。restore はイメージのビルド時に済ませ、`dotnet publish --no-restore`（A6）。
  - JVM（S4）: 実行は `java -Xss512m -XX:+UseSerialGC -jar Main.jar`（Java、Kotlin とも。2026-12-13 から `-Xms64m -Xmx{mem_max_mib}m` を前に足す。上の「ヒープの上限」）。javac は `-J-XX:+UseSerialGC`、kotlinc は `JAVA_OPTS=-Xmx1g -XX:+UseSerialGC`。
  - PHP（2026-12-02）: ソースから `/opt/php` にビルドする（`--disable-all` に cli、bcmath、gmp、ctype、mbstring（`--disable-mbregex`）、pcntl）。opcache は 8.5 から組み込みで、`/opt/php/lib/php.ini` に `memory_limit = -1`、`opcache.enable_cli = 1`、`opcache.jit = tracing`、`opcache.jit_buffer_size = 128M` を書く。コンパイルは `php -l Main.php`（構文エラーを CE にする）で、成果物はソースそのもの。threads の smoke は pcntl_fork の4プロセス。
  - JavaScript と TypeScript（2026-12-02）: Node.js は公式の tarball（最後の stage には `bin/node` だけ）。ライブラリ（AtCoder と同じもの）は `images/sandbox/js/package.json` と `package-lock.json` で固定し、`npm ci` で `/opt/js/node_modules` に入れ、mount.yaml で `/node_modules` に読み取り専用で bind する（Node は作業ディレクトリ `/w` から親をさかのぼって node_modules を探すため。tsc の `--types node` も同じ場所の `@types` を見る）。TypeScript は tsc 7（Go の native 版。`typescript/bin/tsc` が `@typescript/typescript-linux-x64` を起動する）で `--noEmitOnError` を付けて型チェックし、成果物の Main.js を JavaScript と同じく `node --stack-size=262144` で動かす（10^6 段の再帰のため）。どちらも `proc_limit = 128`（Node の内部のスレッドと worker_threads）。
  - clang（2026-12-02、ユーザーの決定）: LLVM の公式のリリースの tarball（`LLVM-<ver>-Linux-X64.tar.zst`。展開には `zstd --long=30` が要る）から clang、lld、libc++ / libc++abi / libunwind とヘッダだけを `/opt/clang` に取り出す（計画の apt.llvm.org は、リリースブランチの最新のスナップショットしか残さず、2026-12-01 に 23.1.7 が 23.1.8~ に置き換わってパッチバージョンで固定できなかったため）。最後のイメージにシステムの gcc は無いので、crt と libgcc は `--gcc-toolchain=/opt/gcc` で GCC のものを使う。C++ は `-stdlib=libc++ -fuse-ld=lld`。libc++ の実行時ライブラリは `/etc/ld.so.conf.d/01-clang.conf`（`/opt/clang/lib/x86_64-unknown-linux-gnu`）。libc++ には `bits/stdc++.h` が無いので、`images/sandbox/clang/bits/stdc++.h`（標準ヘッダを `__has_include` で全部読む）を `/opt/clang/include` に置く。
  - Swift（2026-12-02）: swift.org の debian13 の tarball を `/opt/swift` に置き、lldb、sourcekit-lsp、docc、SwiftPM、clangd、Embedded Swift、`swift_static` などジャッジに要らないものを消す（2.6 GB → 約 1 GB）。実行時ライブラリ（libcurl4t64、libedit2、libsqlite3-0、libxml2、libncurses6、libz3-4、tzdata）は最後の stage の apt で入れる。リンクは同梱の clang が行い、最後のイメージにシステムの gcc は無いので `-Xclang-linker --gcc-toolchain=/opt/gcc` を付ける（付けないと crt と libgcc が見つからず link command failed。stage の自己テストも同じ条件で行う）。モジュールのキャッシュは `-module-cache-path /tmp/swift-module-cache`（`/w` は 128 MiB で inode も少ないため）。`proc_limit = 128`（Dispatch のスレッド）。
  - Zig（2026-12-02）: 公式の tarball を `/opt/zig` に置く。キャッシュは `ZIG_GLOBAL_CACHE_DIR`、`ZIG_LOCAL_CACHE_DIR` で `/tmp` 以下にする（コンパイルのたびに空なので、ReleaseFast の hello world でも数秒〜10 秒かかる）。0.16 から `main` は `std.process.Init` を受け取り、入出力は `std.Io.File.Reader` / `Writer` を使う。
- **smoke の深さの例外**（S3、S4）: 無いものは同等の処理で置き換える。
  - Fortran: threads は同じ計算を逐次で行う（標準のスレッドが無く OpenMP も使わない）。
  - Bash: 再帰は 10^3 段（10^4 段でも数十秒かかる）。threads は4サブシェル。
  - dc: threads は逐次に4回。再帰は 10^6 段のまま。
  - Text: `cat Main.txt` なので、各ケースのファイルに期待出力を書く。
  - Crystal: threads は4つの fiber。Perl: threads は fork した4プロセス。
  - PyPy: 再帰は 5×10^5 段（1段に約 1.1 KB 使い、10^6 段ではデフォルトのメモリ上限 1,024,000 KB を超える）。
  - Raku: 再帰は 10^5 段（10^6 段は smoke の TL 2 秒に収まらない）。

## イメージ
- **名前とタグ**（計画、S3）: `ghcr.io/mofecoder/mofe-toolchain-gcc:<ver>`、`ghcr.io/mofecoder/mofe-judge-sandbox:<YYMM>` と `:sha-<短い sha>`（smoke と e2e は sha のほう）、`ghcr.io/mofecoder/mofe-judge-worker:<sha>`。e2e.yml のデフォルトは `mofe-judge-sandbox:sha-7aa3f05`。
- **GCC**（S3）: 16.2.0（2026-12-02 に 15.3.0 から上げた）。`--disable-bootstrap`（bootstrap しない。CI の時間を約 1/3 にするため）。gmp / mpfr / mpc / isl はツリー内で静的リンクし、`/opt/gcc` だけで動く。toolchain イメージは `FROM scratch` で `/opt/gcc` だけ。バージョンを上げるときは `images/gcc/Dockerfile` の `ARG GCC_VERSION` と `images/sandbox/Dockerfile` の `GCC_IMAGE` を変える（README の「言語をアップデートする」）。
- **sandbox の base**（S3）: `criyle/go-judge:v1.14.2`（Debian 13）＋ apt の binutils と libc6-dev。
- **mount.yaml**（S2、S3、S4）: `images/sandbox/mount.yaml` に自前で持つ（公式は `/opt` を見せない）。`/opt/<ツールチェーン>` を読み取り専用の bind で足す。tmpfs は `/w` 128m・nr_inodes=16k、`/tmp` 256m・nr_inodes=16k。
- **seccomp**（S4）: go-judge のデフォルト（moby.yaml）に、Docker のデフォルトでは許可されている `copy_file_range`、`sendfile`、`memfd_create`、`rt_sigqueueinfo`、`rt_tgsigqueueinfo`、`tkill` を足した `images/sandbox/seccomp.yaml` を `ES_SECCOMP_CONF=/opt/seccomp.yaml` で読ませる（デフォルトでは Java、C#、Crystal が落ちた）。調べる用に default_action を log にした `/opt/seccomp-audit.yaml` も入れ、images.yml の smoke が落ちたら dmesg を Summary に出す。
- **images.yml のトリガ**（S3）: workflow_dispatch はデフォルトブランチにファイルが無いと使えないので、feature/go-judge への push でも動かす。GCC は `images/gcc/**` が変わったときだけビルドする。gojudge-facts.yml も同じ理由で push で動く。
- **Mac での確認**（S4）: linux/amd64 エミュレーションでは go-judge が seccomp を入れられないので、デバッグのときだけ `-no-seccomp` で起動する。時間の値は使わない。
- **シークレット**（計画）: judge サーバの `/etc/mofe-judge/` に置き、compose で読み取り専用でマウントする（DB の接続情報、GCS のキー、go-judge の auth token、Discord の webhook）。

## DB
- **本番とテスト**（S9c）: 本番は **MySQL 8.4**（backend の VPS に同居。手順書 https://claude.ai/artifact/775cuWr3dDaxve3VvLpmcy で MariaDB 10.0.19 から移す）。サーバの文字コードは `utf8mb4` / `utf8mb4_0900_ai_ci`（手順書の `mofe.cnf`）。テスト DB（compose.test.yaml の 3307 番、compose.e2e.yaml）は `mysql:8.4` で、文字コードと TLS は `mofe.cnf` に合わせる。sql_mode は 8.4 のデフォルト（`STRICT_TRANS_TABLES`、`ONLY_FULL_GROUP_BY` など）で、テストも本番も同じ。
- **json 型**（S9c）: 使ってよい（MariaDB 10.0 の制約は無くなった）。今ある `testcase_results.outputs` は text（本番は CONVERT TO で mediumtext）のまま変えない。
- **`VALUES()`**（S9c）: `register_worker` の `ON DUPLICATE KEY UPDATE … = VALUES(…)` は 8.4 では非推奨の警告（1287）が出るだけで動くので、そのままにする（テストも e2e も 8.4 で通る）。
- **移行で変わるスキーマ**（S9c）: 手順書の当日 7 で全テーブルを `CONVERT TO CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci` にする。utf8mb3 だったテーブルの `TEXT` は文字数を保つため `MEDIUMTEXT` になり（`submissions.compile_error`、`testcase_results.outputs`、`posts.content`、`users.tokens`）、本番のスキーマが backend の schema.rb とずれる（害はない。backend のテストは CONVERT TO の後でも 543 件通る。S9c の A2）。
- **schema**（S9c）: `tests/schema/schema.sql` は `tools/dump-schema.sh` で作る。デフォルトは**仮**: backend の開発 DB（mysql:8.0）の `--no-data` の dump を使い捨ての mysql:8.4 に入れ、当日 7 と同じ CONVERT TO を当ててからもう一度 dump する（view は入れない、AUTO_INCREMENT と DEFINER は除く）。本番の `mysqldump --no-data` が取れたら `tools/dump-schema.sh --from <file>`（AUTO_INCREMENT と DEFINER を除くだけ）で差し替える。テストは外部キーの先を作らず `FOREIGN_KEY_CHECKS = 0`。backend の migration を足したら作り直し、`cargo sqlx prepare -- --all-targets` を流す。
- **確保**（S6、S7 の後のレビュー）: 回収（lease 切れ）→ WJ → WR の3つの UPDATE（WJ と WR は `WHERE status = ? … ORDER BY updated_at LIMIT 1`。index `[status, updated_at]` を使うため）。デッドロック（1213）、ロック待ちのタイムアウト（1205）、確保の直後にリジャッジされて読めないときは、その回は取れなかったものとしてやり直す（1回の acquire で3回まで）。
- **judge_attempts**（S6）: 通常の確保は `judge_attempts + 1`（abandon で戻した提出も数え続ける）。3 を超えたら（4回目の確保で）IE。
- **abandon の戻し先**（S6）: 確保したときの status が `WR` なら `WR`、それ以外は `WJ`。
- **IE と updated_at**（S6、S7 の後のレビュー）: IE は `status = 'IE'`、トークンと lease を NULL、`updated_at = NOW(6)`、`deleted_at IS NULL` 付き。release と set_status も `updated_at = NOW(6)`。abandon と extend は書かない（キューの順番を変えないため）。
- **worker_id**（S6、S9a）: `[db] worker_id`（`MOFE_DB_WORKER_ID`）。無ければ `<hostname 37文字まで>-<ULID>`。**本番ではサーバごとに固定する**（`judge-1`、`judge-2`。deploy/compose.yaml で設定する）。デフォルトのままだと起動のたびに `judge_workers` の行が増え（消す処理は無い）、手で切り替えた accepting も再起動でデフォルト（1）の新しい行に戻る。固定すれば `register_worker` の `ON DUPLICATE KEY UPDATE` で同じ行を使い、accepting が残る。2台に同じ id を付けない（heartbeat と accepting が混ざる）。ジャッジ待ちの詰まりを確かめる役は id がいちばん小さい worker（`judge-1`）。
- **accepting**（S7）: heartbeat（30 秒ごと）で読み、slot はジョブを取る前に見る。judge_workers の行が消えていれば登録し直し、accepting は残す。bench_ms は起動ごとに NULL に戻してから書く。
- **lease を失ったときの止め方**（S7）: `/run` を呼ぶ前に中断の印を確かめる協調的な中断（`judge::runner::Cancel`）。`select!` で実行中の `/run` を捨てると、成功して返ってくるはずだった fileId を知らないまま残すため（worker を止めるときは捨てる。「ジャッジ」の「止め方」）。遅れは `/run` 1回分（最長 30 秒）で、書き込みはトークンで守られる。
- **TLS**（S9c）: worker と shadow は `?ssl-mode=verify_identity&ssl-ca=/etc/mofe-judge/db-ca.pem` で、インターネット越しに backend のグローバル IP へつなぐ。証明書は手順書の自前の CA（P-256）で、SAN は IP だけ（backend のプライベート IP とグローバル IP）。rustls は IP の SAN を検証する（名前でつなぐと落ちる）。ユーザーは `REQUIRE SSL`（手順書の当日 10。worker は role `mofe_worker_role`）。`ssl-mode=disabled` は使わない。`tests/db_tls.rs` が、正しい CA でつながり `Ssl_cipher` が空でないこと、別の CA と SAN に無い名前（`localhost`）で落ちること、REQUIRE SSL のユーザーが平文では 1045 で断られることを確かめる（証明書は `tools/gen-test-certs.sh` が手順書と同じ openssl のコマンドを ubuntu:26.04 で流して `tests/tls/` に作る。gitignore）。worker の sqlx には `mysql-rsa` が無いので、caching_sha2_password の完全認証は TLS の上でしかできない（平文の接続はクライアント側で失敗する。TLS でしかつながないので困らない）。
- **接続とタイムアウト**（S9c）: プールは `acquire_timeout` 10 秒（接続の確立と ping を含む。デフォルト 30 秒）、`idle_timeout` 4 分（GCE は 10 分使われていない TCP 接続を黙って落とすので、それより短く。デフォルト 10 分）。sqlx には実行中のクエリのタイムアウトが無く、回線が黙って切れると TCP の再送が終わるまで（十数分）待つので、`Db` の公開メソッドはすべて `db::timed`（30 秒、`DbError::Timeout`）を通す。タイムアウトはジャッジでは Retry（abandon）、heartbeat では次の回に試す。捨てた future が持っていた接続は、sqlx がプールに戻す前の ping で確かめ、だめなら閉じる。e2e の `RESILIENCE=1`（DB の再起動、`pause` 60 秒、その時点の接続を iptables で黙って捨てる）は、変更の前も後も回復した（PROGRESS.md の S9c の準備）。主な対策は `idle_timeout` で、操作のタイムアウトは保険。
- **旧ジャッジと MySQL 8.4**（S9c の A1）: 旧ジャッジ（legacy/coexist）と cafecoder-docker-rs の sqlx 0.7.1 は TLS の feature が無いので、プライベートネットワークの中だけで平文でつなぐ（`ssl-mode` を付けない。PREFERRED でも平文になり、`required` はエラー）。caching_sha2_password の完全認証は平文のまま RSA で公開キーを取って通る（だめなら `mysql_native_password = ON` にしてそのユーザーだけ作り直す。これも通る）。cafecoder-docker-rs は `testcase_results.score` に文字列 `'NULL'` を入れるので、8.4 の strict の sql_mode では失敗する。手順書の `mofe.cnf` の `init_connect` で、旧ジャッジのユーザーだけ sql_mode を空（MariaDB 10.0 と同じ）にする（deploy.md の 7）。

## GCS
- **バケット**（S6、S7b）: `source_bucket`（デフォルト `cafecoder-submit-source`。提出のソースと `checker_sources/…`）、`testcase_bucket`（デフォルト `cafecoder-testcase`。`<uuid>/input|output/<name>`）、`output_bucket`（デフォルトは空＝保存しない。本番は `mofe-judge-output`）。env は `MOFE_GCS_SOURCE_BUCKET`、`MOFE_GCS_TESTCASE_BUCKET`、`MOFE_GCS_OUTPUT_BUCKET`。
- **クライアント**（S6、S7b）: SDK を使わず、JSON API の list、get（`alt=media`）、upload（`uploadType=media`）だけを reqwest で呼ぶ（`src/storage/gcs.rs`）。トークンは gcp_auth、scope は `devstorage.read_write`。endpoint がデフォルト以外（fake-gcs-server）なら認証しない。再試行は 5xx / 429 / 通信エラーだけ、200 ms からの指数バックオフで最大3回。オブジェクト名は1つのパス要素として符号化する。
- **checker のデフォルトのパス**（S6）: `problems.checker_path` が NULL か空なら `checker_sources/wcmp.cpp`（source バケット。Rails と同じ。旧 judge の `checker_path/wcmp.cpp` は誤り）。
- **キャッシュ**（S6、S7）: `[cache] dir`（worker から見た場所）と `sandbox_dir`（go-judge から見た場所、デフォルト `/cache`）。`tc/<uuid>/<name>.<generation>.in|out`、`checker/<sha256>`。ジャッジは読み取りロック、evict は書き込みロック。ジャッジの後に他の slot がジャッジしていなければ evict（最短 60 秒おき）、合間が無ければ 10 分おきに書き込みロックを待つ。テストケースの古い generation は sync では消さず evict で消す（S7 の後のレビュー）。

## ジャッジ
- **status の順**（S7）: go-judge が Nonzero Exit Status / Signalled / Dangerous Syscall を返しても、`max(time, runTime) > TL` なら TLE、メモリ超過なら MLE を先に見る（TLE → MLE → RE。旧ジャッジと同じ）。
- **コンパイルの OLE と CE**（S7、S7 の後のレビュー）: コンパイルの stdout / stderr の collector（64 KiB）は `pipe: true`。Output Limit Exceeded でも終了コード 0 で成果物がそろっていれば成功（警告が多いだけでは CE にしない）。成果物が欠ければ CE。Dangerous Syscall は CE（実行では RE、判定用プログラムでは IE）。
- **collector の `pipe: true`**（S7 の後のレビュー）: `pipe` の無い collector はサンドボックスの中のファイルに書かれ、書いた量がメモリに数えられ、約 128 MiB で書けなくなる。`pipe: true` なら `max` を超えたぶんを捨てる。stdout は copyOutCached するのでファイルのまま。
- **実行の stderr**（S7 の後のレビュー、S7b）: 上限 4 KiB、`pipe: true`。stderr だけが上限を超えた Output Limit Exceeded は正常終了として扱う。デバッグ提出で `user_stderr` を保存するときだけ `max` を `max_bytes` にする。
- **コンパイルの cpuLimit**（S7 の後のレビュー）: `30 s × 実際に使うコアの数`、clockLimit は 30 s。コアを借りられずに1コアで動くときは 30 s。
- **checker**（計画、S7）: `./checker in.txt out.txt ans.txt`、CPU 10 s、wall 20 s、メモリ 1 GiB、procLimit 1、stdout と stderr は 64 KB（`MofeJudge::Score` を確実に読むため）。`[testlib]` の `version` の1行目を起動時に取り、`checker_key` に混ぜる。
- **stackLimit**（計画、S1）: メモリの上限と同じ値。デフォルトは環境で違うので必ず指定する。
- **score と Min**（S7）: `testcase_results.score` は TLE、MLE、OLE、RE が 0、IE が NULL、それ以外は `MofeJudge::Score`（無ければ NULL）。旧ジャッジは TLE などのケースを集計で飛ばしていたので、**集計が Min の問題では TLE などのケースがあると点が 0 になる**（旧ジャッジは残りのケースの最小値）。Sum と Max は変わらない。
- **採点の端**（S7）: 旧 scoring.rs と同じ。集計 None はケースの無い集合を満点とみなす。Sum / Max / Min は結果が初期値のままなら 0。結果の無いケースは「AC でない・score 無し」。
- **compile_error**（S7、S9c）: stdout と stderr をつなげ、65,535 バイト以内に文字の境目で切る。BMP の外の文字は U+FFFD に置き換える（本番が utf8mb3 だったため。MySQL 8.4 への移行で utf8mb4 になったが、害は無いので残す）。
- **IE の point**（S7）: IE と CE の最終結果は point 0。ジャッジの途中で `Fatal`（言語が無い、checker の CE、GCS に無いなど）になったときは status だけ IE にし、point などは NULL のまま。
- **slot**（S7）: `[worker] slots` のデフォルトは空（`MOFE_SLOTS=` も空）で、`thread_siblings_list` から物理コアごとに番号の小さい論理 CPU を1つ選び、コア 0 と同じ物理コアは除く。`compile_cores` が 2 以上の言語は空いているコアを待たずに借りる。`[worker] image_tag`（`MOFE_WORKER_IMAGE_TAG`）、`languages`（`MOFE_WORKER_LANGUAGES`、デフォルト `/usr/local/share/mofe-judge/languages.toml`。worker のイメージに同梱）。
- **bench**（S7）: `src/bench.cpp` を cpp23 で1回コンパイルし、各 slot のコアで動かして最大の `max(time, runTime)`（ms）を bench_ms に書く。失敗しても止めない。中身を変えると過去の値と比べられなくなる。
- **止め方**（S7、S7c、S9c）: SIGTERM か Ctrl-C で新しいジョブを取らない。ジャッジ中の提出は、**実行中の `/run` を待たずにジャッジの future を捨て**（`pipeline::judge_submission` の `select!`）、abandon する（judge_attempts は数え続ける）。abandon は 5 秒、知っている fileId のクリーンアップは 5 秒まで（ベストエフォート。abandon できなければ lease 切れ（90 秒）で回収される）。まとめている途中の通知は最大 10 秒待って送る。
  - 理由: コンパイルの clockLimit は 30 秒、checker は 20 秒で、`/run` を待つと Spot の回収の猶予（30 秒。shutdown script は `-t 25`）に収まらない。go-judge は HTTP の要求が切れると中のプロセスをすぐ止める（gojudge-facts.md の「`/run` の途中で HTTP を切ったとき」）。ただし提出の stdout（collector の `copyOutCached`）の fileId は作られ、worker はそれを知らない。そこで worker は起動したとき、ジャッジを始める前に go-judge に残っている fileId をすべて消す（`worker::sweep_gojudge_files`。sandbox はその worker 専用。同じ sandbox で shadow 比較を流している最中ならそのジャッジはエラーになるので流し直す）。Spot の回収では VM ごと止まり、sandbox の `/dev/shm` も消える。
  - lease を失ったとき（`CancelReason::LostLease`）は今までどおり `/run` を待つ（止める期限が無いので、fileId を確実に消すほうを取る）。
  - e2e の `STOP=1`（`tools/e2e.py stop`）が、長いコンパイルと長い実行のジャッジ中に `docker compose stop -t 25 worker` を送り、止まるまでの秒数、ジャッジ待ちに戻ること、起動し直した後にジャッジし終えて fileId が残らないことを確かめる。

## 判定方式とジョブの種類
- worker のジャッジを「ジョブの種類（`Submission`、S10 の `CodeTest`）」「判定方式（`Batch`、S12 の `Interactive`、S10 の1回だけ実行する方式）」「判定用プログラム（checker、S12 の interactor。`src/judge/program.rs` でコンパイルしてキャッシュ）」「結果の書き先（`Reporter`。今は `SubmissionReporter`、S10 で `CodeTestReporter`）」に分けた。共通の流れは 準備 → コンパイル → 判定方式ごとの実行 → 書き先へ記録 → クリーンアップ（詳細設計 ②-8）。`Lease` は `target` を持つ。
- S10 で足すもの: `CodeTest` の種類、1回だけ実行する方式（`judge::code_test`。`JudgeMethod` の枝ではない）、`CodeTestReporter`、`next_job` の順番（コードテスト → lease 切れの回収 → 通常の提出）。IE は同じ `Notifier` で通知し、ジャッジ待ちの詰まりには含めない。詳しくは「コードテスト」。
- S12 で足したもの: `src/judge/method/interactive.rs` と `JudgeMethod::Interactive`。`pipeline::method_for` が `problems.judge_type` を見て checker か interactor をコンパイルする。詳しくは「インタラクティブ」。

## 出力の保存
- **対象者**: backend の `Api::ProblemPolicy#admin_or_writer?` に当たる人（contest admin、問題の writer、承認済みの tester、official_mode のコンテストの writer / tester）。見られるのも同じ範囲。
- **何を保存するか**は `submissions.output_capture`（string limit 16、NULL 可）で決める。worker は役割を知らずこの値だけに従う。`NULL` は保存しない、`all` は全ストリーム。将来の `user`（提出の stdout / stderr だけを一般のユーザーにも見せる）は worker の解釈を1つ、Rails の policy を1つ足すだけ。未知の値は保存せず warn。出力バケットが無ければ常に保存しない。
- **ストリーム**: `user_stdout`、`user_stderr`、`checker_stdout`、`checker_stderr`、`interactor_stdout`、`interactor_stderr`（S12。インタラクティブの問題の中身は「インタラクティブ」）。実行されなかった checker のストリームは載せない。
- **testcase_results.outputs**: **text**（NULL 可）に JSON の文字列（決めたときの本番の MariaDB 10.0 に json 型が無かった。S9c で MySQL 8.4 になったが列は変えない）。`{"prefix":"<submission_id>/<judge_token>/<testcase_id>/","streams":{"user_stdout":{"size":1234,"saved":1234,"truncated":false}, …}}`。`size` は元の大きさ（分かるときだけ）、`saved` は保存したバイト数、`truncated` は先頭だけか。`error` は `upload`（保存できなかった）か `capture`（go-judge から取り出せなかった）で、どちらも `saved` は null。migration は backend の `db/migrate/20261128120000_add_output_capture.rb`。
- **オブジェクト名**: `<submission_id>/<judge_token>/<testcase_id>/<stream>`（リジャッジの古い試行と混ざらない）。
- **取り出し方**: 提出の stdout は copyOutCached の fileId を消す前に `Client::get_file_head(id, max_bytes)`（Content-Length を size に。OLE のときは `max` + 1 なので null）。`user_stderr` は collector で受け取り、`CollectSizeExceeded` なら truncated、size は null。checker は手元の 64 KiB。copyOut で受け取るものは UTF-8 でないバイトが U+FFFD になる（画面で見る用途なので受け入れる）。
- **上限**: ストリーム1つにつき 1 MiB（`[output] max_bytes`、`MOFE_OUTPUT_MAX_BYTES`）。超えたら先頭だけ保存し、画面に「途中まで」。
- **ジャッジに影響させない**: 取れなくてもアップロードできなくても status は同じ。アップロードしてから、outputs 付きの INSERT をトークンを確かめる UPDATE と同じトランザクションで行う。保存先は `src/storage/outputs.rs` の `OutputStore`（R2 などに替えるときはここだけ）。
- **バケット**: `mofe-judge-output`。Uniform bucket-level access、公開アクセスの防止、既存のバケットと同じリージョン、lifecycle は3日で削除（`{"rule":[{"action":{"type":"Delete"},"condition":{"age":3}}]}`）。IAM は worker に `roles/storage.objectCreator`、backend に `roles/storage.objectViewer`（どちらもこのバケットだけ）。作るのはユーザー（S9）。
- **backend**: 提出の `?debug=1`（`admin_or_writer?` でなければ 403）で `output_capture = 'all'`。`Api::SubmissionPolicy#output_streams`。API `GET /api/contests/:contest_slug/submissions/:id/testcase_results/:testcase_result_id/outputs/:stream`（`text/plain`、`?download=1` で attachment。403 / 404 / 410）。期限切れは `testcase_results.created_at + 3日`（GCS の削除は最大1日ほど遅れるため）。API の `outputs` は `{ expired, streams: [{ stream, size, saved, truncated, error }] }`（配列。frontend がキーを camelCase にするため）。GCS のクライアントは `get_judge_output(name)`、出力のバケットは `skip_lookup: true`。順位表はデバッグ提出を除く。リジャッジは変えない。開発用に `MOFE_GCS_ENDPOINT`（手元で試すときは必ず使う。無いと本番のバケットにつながる）。
- **frontend**: チェックボックスは runtimeConfig `debugSubmission`（`NUXT_PUBLIC_DEBUG_SUBMISSION`、デフォルト false）が true のときだけ。旧ジャッジは出力を保存しないので、S9 で新しい worker に切り替えるときに true にする。出す条件は「その課題が writtenTasks にあるか contest.isAdmin」（未承認の tester は backend が 403）。

## 通知
- **方式**: IE とジャッジ待ちの詰まりは worker から Discord の webhook に直接送る。judge の停止は Healthchecks.io への ping が途切れることで検知する（Healthchecks.io が Discord に知らせる）。Sentry などは使わない（比べた表は記録の Artifact）。worker の起動・停止と、やり直しが続くことは通知しない。
- **IE を送る場所**: `judge_submission` の `Fatal`、最終結果が IE（checker の終了コード 3 など。理由は IE になったテストケースの名前を5件まで）、slot の `GaveUp`（やり直しの上限。`AcquireOutcome::GaveUp` に `problem_id` と `attempts`）。Fatal の IE の書き込みが0行（lease を失っていた）なら、IE は書いていないので通知しない。
- **Embed の形**: 通知1件を Embed 1つに。IE は赤（title「IE: 提出 #N」のリンクが `<site_url>/contests/<slug>/submissions/<id>`、理由は改行を残したコードブロックで 400 文字まで、field「問題 ID」、footer に worker_id）。詰まりは橙（いちばん古い提出の待ち時間、field「ジャッジ待ち N 件」、footer は worker だけ）。解消は緑（最初の通知から N 分）。content は1行の要約（「🔴 **IE**: 提出 #N」「ジャッジが詰まっています」「ジャッジの詰まりが解消しました」など）。1通の Embed は 10 個・合計 6,000 文字まで、超えたぶんは content の「…ほか N 件」。理由の中の ``` は ''' にする。コンテストに属さない問題か `site_url` が空ならリンクを付けない。
- **送り方**（`src/notify/`）: `Notifier` は mpsc のキューと送信タスク。最初の1件はすぐ送り、その後 60 秒のものは1通にまとめる。キューがあふれたら捨てて件数だけ数える。`allowed_mentions: {"parse": []}`。429 は `retry_after`（無ければ `Retry-After`、無ければ 1 秒）を最大 60 秒、5 回まで待つ。5xx は2回までやり直す。送れなくてもジャッジには影響させない。
- **ジャッジ待ちの詰まり**（S7c、S8b）: heartbeat のときに、heartbeat_at が 90 秒以内で id がいちばん小さい worker だけが確かめる。`status = 'WJ' AND judge_token IS NULL AND deleted_at IS NULL` のいちばん古い updated_at が `queue_stall_minutes`（デフォルト 5）より真に長ければ通知（待ち時間は DB の時刻）。続くあいだは 30 分おきに送り直し、解消したら1回だけ送る。確かめる役でなくなったら状態を捨てる。WR は数えない。`legacy_judge` のときは旧ジャッジの言語を数えない（S8b）。
- **ping**: heartbeat のたびに、DB への heartbeat の書き込みと go-judge の `/version` の両方が成功したときだけ `GET <healthcheck_url>`。最初の ping は起動の 30 秒後。止める合図の後は送らない。Healthchecks.io は period 1 分、grace 3 分、チェックごとに Discord 連携を有効にする（down は最後の ping の約4分後）。デプロイのときはチェックを一時停止する。
- **設定**: `[notify] discord_webhook`（`MOFE_NOTIFY_DISCORD_WEBHOOK`）、`healthcheck_url`（`MOFE_NOTIFY_HEALTHCHECK_URL`。サーバ1台に1つ）、`site_url`（`MOFE_NOTIFY_SITE_URL`）、`queue_stall_minutes`（`MOFE_NOTIFY_QUEUE_STALL_MINUTES`）。空ならその通知はしない。Config の Debug では webhook、ping の URL、auth_token、DB のパスワードを `***` に伏せる。
- shadow モードは通知も ping もしない。

## コードテスト
任意の入力でコードを1回だけ実行する。judge は段階 A（DB に触れない部分: go-judge の実機確認、`pipeline::compile_source`、`request::code_test_run`、`judge::code_test`、通知）と段階 B（DB、確保、パイプライン、e2e。backend の migration 17a50a1 の後）を済ませた。**本番へのデプロイは S9c の後**（ユーザーの確認を取る。deploy.md の 9）。backend の API（`POST /v4/code_tests`、`GET /v4/code_tests/:id`）と削除（`code_tests:cleanup`）は backend f17e6a0。

### backend への依頼（backend のセッションが読む）
- **migration**: feature/code-test の `20240710050649_create_code_test.rb`（feature/go-judge の b439723）を土台に、次を足す。本番に当たっていないので、ファイルを直接直すか新しい migration にするかは backend が決める。
  - `compile_error`（text。worker が 65,535 バイト以内に切る）、`exit_code`（integer、NULL 可）
  - **`stdout_size`、`stderr_size`**（bigint、NULL 可。出力の元のバイト数。詳細設計 ①-5 の2 に無い列で、画面で「残り N バイト」を出すため）
  - `judge_token`（string 26、unique）、`judge_worker`（string 64）、`lease_until`（datetime(6)）、`judge_attempts`（tinyint、デフォルト 0、NOT NULL）
  - index: `[status, created_at]`、`judge_token`（unique）、`lease_until`
  - `standard_in`、`standard_out`、`standard_error` は 100,000 文字（utf8mb4 で最大 400,000 バイト）なので **mediumtext**（今の `t.text … limit: 100000` で mediumtext になる。変えないこと）。
- **ソース**: submissions と同じく source バケットに置き、`path` に書く（worker は `path` で読む）。
- **言語**: active な新しい言語の key だけを受け付ける。【旧】の項目（旧ジャッジの言語）は不可。`MOFE_JUDGE_LANGUAGES=old` のあいだは新しい言語が active でないので、コードテストは使えない（画面も出さない）。使えるのは `both` / `new` から。
- **制限**: 入力は 100,000 文字まで（backend で検証）。TL 5 秒とメモリは worker が固定で持つので、backend は送らない。ユーザーごとに同時 1 件（status が WJ / CP / WIP なら 409）。
- **status**: Rails が WJ で作る。worker が CP → WIP → OK / CE / TLE / MLE / OLE / RE / IE。ジャッジ中は WJ / CP / WIP（judge_token の有無で見てもよい）。リジャッジは無い。
- **結果の列**:
  - `standard_out` / `standard_error` は先頭 100,000 文字（UTF-8 でないバイトは U+FFFD）。
  - `stdout_size` / `stderr_size` は元のバイト数。残りは「size − 保存した文字列のバイト数」（U+FFFD の分だけずれうる。UTF-8 でない 1 バイトが 3 バイトの U+FFFD になるため）。**NULL は大きさ不明**（その出力が 64 MiB を超えたとき。stdout なら status は OLE、stderr だけなら OK のまま）。
  - `exit_code` は OK で 0、RE で終了コード、シグナルなら 128 + 番号（SIGSEGV は 139）、TLE / MLE / OLE / CE / IE は NULL（Dangerous Syscall の RE も NULL）。
  - CE は `compile_error` だけ（64 KiB まで。stdout と stderr をつなげたもの）。
  - `execution_time` は ms（max(CPU 時間, wall 時間)）、`execution_memory` は KB。CE と IE は NULL。
- **定期の削除**: 7 日より古い行を消す（backend の定期処理）。ジャッジ中の行が消えても worker は LostLease で止まるだけ（害はない）。
- **本番の順番**（S9c の後）: migration → worker の DB ユーザーに `GRANT SELECT, UPDATE ON mofe_production.code_tests TO 'mofe_worker_role'` → 新しい worker のイメージ → backend の API と frontend の画面。古い worker は code_tests を見ないので、先に API を出すと WJ のまま残る。
- **手元**: migration を backend-db-1（開発 DB）に当てたら、コミット ID を judge のセッションに伝える（`tools/dump-schema.sh` が開発 DB から `tests/schema/schema.sql` を作るため）。

### worker の決めたこと
- **読む列**: id、lang、path、standard_in（NULL は空）、status、judge_token、lease_until、judge_attempts。**書く列**: status、standard_out、standard_error、stdout_size、stderr_size、compile_error、exit_code、execution_time、execution_memory、judge_token、judge_worker、lease_until、judge_attempts、updated_at。権限は `SELECT, UPDATE`（deploy.md の S10 のデプロイ。手順書の当日 10 は変えない）。
- **確保の順番**: コードテストの WJ → lease 切れの回収（submissions、code_tests）→ 提出の WJ → WR。コードテストは1回の実行で短いので先に取る。`legacy_judge` で除かない（旧ジャッジの言語はそもそも受け付けない）。shadow 比較は関係しない。
- **lease、judge_attempts、abandon**: 提出と同じ（lease 90 秒、30 秒ごとに延長、3 を超えたら IE、SIGTERM で abandon）。abandon の戻し先は WJ。IE は status だけ（出力などは NULL のまま）。
- **制限**（`request::CODE_TEST_LIMITS`）: TL 5 秒（cpuLimit 5.2 秒、clockLimit 6 秒）、メモリは提出と同じ 1,024,000 KB。stdin は `content` で渡す。status は提出の実行と同じ `run_outcome`（TLE → MLE → RE の順、stderr だけの OLE は正常終了）で、正常終了が OK。
- **出力の取り方**（gojudge-facts.md の「コードテストの出力」）: stdout（collector、64 MiB）と stderr（`pipe: true`、64 MiB）の**両方を copyOutCached** にし、`GET /file` で先頭 400,003 バイト（100,000 文字に足りる量）を読み、Content-Length を size にする。上限を超えた collector（`CollectSizeExceeded`）は size を NULL。stderr は `pipe: true` なのでメモリに数えられない（200 MiB 書いても 0.75 MB）。読めない・fileId が無いときは Retry（abandon）。読んだらすぐ fileId を消す。
- **IE の通知**: 提出と同じ `Notifier`。content「🔴 **IE**: コードテスト #N」、Embed の title「IE: コードテスト N」（提出の「IE: 提出 N」に合わせて # を付けない）、リンクと問題 ID は無い。ジャッジ待ちの詰まり（`queue_stall_minutes`）には含めない。
- **コード**: `pipeline::compile_source`（提出と共有）、`request::code_test_run`、`judge::code_test`（`CodeTestStatus`、`CodeTestResult`、`Output`、`CodeTestReporter`、`execute`、`run_once`）。`JudgeMethod` には入れない（テストケースも判定用プログラムも無く、形が違うため）。
- **DB**（段階 B）: `LeaseTarget::CodeTests`。code_tests には `deleted_at` が無いので、UPDATE の条件は `id` と `judge_token` だけ（backend が行を消すと0行で LostLease）。`set_status` と `release`（ジャッジの途中の IE）は status だけを書き、結果は `release_code_test`（`CodeTestVerdict`）。確保は `Db::acquire` の中で順番を決め、`Job` は `Submission` と `CodeTest` の enum、上限を超えたら `AcquireOutcome::CodeTestGaveUp`（IE と通知）。WJ は `ORDER BY created_at`（index `[status, created_at]`）。
- **パイプライン**（段階 B）: `pipeline::judge_code_test`。lease の延長、SIGTERM の abandon、クリーンアップ、Fatal の IE は `run_leased` で提出と共有する。書き先は `job::CodeTestDbReporter`（CP、WIP、CE、結果）。CE の `compile_error` は 65,535 バイト以内に文字の境目で切り、BMP の外の文字はそのまま（code_tests は utf8mb4。提出の compile_error と違う）。言語が無いか active でないとき、ソースが GCS に無いときは Fatal（IE と通知）。
- **e2e**（段階 B）: `tests/e2e/cases.toml` の `[[code_test]]`（9 件。cpp23 と python で OK、stdin を返す、100,000 文字を超える stdout、終了コード 3 とシグナルの RE、TLE、OLE、CE、無い言語の IE と通知）。`tools/e2e.py` の seed / wait / verify は常に流す（e2e.yml は変えない）。worker のユーザーの権限に `SELECT, UPDATE ON code_tests`。shadow の「DB が変わらない」の CHECKSUM に code_tests を足した。`tools/e2e.py` の `mysql` は `--default-character-set=utf8mb4`（付けないと latin1 になり、seed の日本語が二重に符号化される）。IE の通知は最初の1通の後 60 秒まとめるので、verify は通知を 75 秒まで待つ（コードテストの IE が先に届くと、提出の IE は 60 秒後の2通目になる）。

## TLE ノックアウト
提出ごとに選べる（デバッグ提出と同じく提出の列。選べるのは提出できる人全員）。TLE が出たら、部分点が得られなくなったケースを実行せずに終える。judge（worker）は済ませた。backend と frontend は下の依頼（プロンプトは別に渡す）。**本番の順番**: migration → この変更を含む worker のイメージ → backend と frontend。**この変更を含む worker は列が無いと確保で失敗する**ので、migration より先に入れ替えない（入れ替え前の worker は列を読まないので、migration だけ先に当てるのは構わない）。

### 規則（ユーザーの決定）
- 最初の TLE までは全部実行する（TLE の前の WA などでは打ち切らない）。
- TLE の後は、ケースを含む集合のうち「集合 ⊆ AC のケース ∪ 実行していないケース」のものが1つでもあれば実行し、無ければ飛ばす。どの集合にも属さないケースは飛ばす。点が 0 の集合（サンプルなど）も、条件を満たせば実行する。
- 合計・最大・最小の集合も同じ規則（飛ばしたケースの点が失われることがある）。そのため、問題の設定がデフォルト（NULL）のときは、集計が合計・最大・最小の集合が1つでもあれば無効。問題で明示的に有効にしたときは使い、frontend が警告を出す。
- 飛ばしたケースの testcase_results は書かない。採点は結果の無いケースとして扱う（今の `scoring` のまま）。通常の集合だけの問題では、点はノックアウトしないときと同じ。最終結果は実行したケースの中で最も悪いもの（飛ばしたケースが WA になるはずでも TLE と出ることがある）。

### backend への依頼（backend のセッションが読む）
- **migration**: `submissions.tle_knockout`（boolean、NOT NULL、デフォルト false）、`problems.tle_knockout`（boolean、NULL 可。NULL はデフォルト）。judge の `tests/schema/schema.sql` には手で足してある（`tinyint(1) NOT NULL DEFAULT '0'` と `tinyint(1) DEFAULT NULL`、どちらも表の最後）。当てたらコミット ID を judge のセッションに伝える（`tools/dump-schema.sh` で作り直す）。
- **問題で使えるか**（worker の `knockout::enabled` と同じ）: `problems.tle_knockout` が true / false ならそれ。NULL なら、削除されていない testcase_sets の aggregate_type がすべて `all`（0）なら true（集合が無くても true）。
- **提出**: `POST …/submit` に `?tle_knockout=1`。問題で使えて、lang が旧ジャッジの項目でないときだけ true を保存する。旧ジャッジの言語なら 422「旧ジャッジの言語では TLE ノックアウトを使えません。」（旧ジャッジは列を読まない）。問題で使えないときは 422 にせず false で保存する（画面が古いだけなので）。worker はジャッジのときに問題の設定と合わせてもう一度決める（リジャッジの前に問題で無効にしたときなど）。リジャッジは列を変えない。
- **提出の詳細**: 今は `r_count < t_count` で結果を隠すが、ノックアウトした提出はジャッジが終わっても件数が足りない。`tle_knockout` で、ジャッジが終わっている（`judge_token` が NULL で、status が WJ / WR / CP / WIP でない）なら隠さない。飛ばしたケース（結果の無いケース）を返し、集合ごとの集計でも数える。`tleKnockout` を提出の一覧と詳細に返す。
- **問題の管理**: `tle_knockout`（true / false / null）を更新できるようにし、管理の API で生の値と、デフォルトの値（集合から決まるもの）と、実際に使えるかを返す。コンテストの問題（task）の API で、実際に使えるかを返す。

### worker の決めたこと
- **読む列**: `submissions.tle_knockout`（確保のとき）、`problems.tle_knockout`（準備のとき）。権限は今のまま（表の SELECT）。
- **コード**: `judge::knockout`（`enabled`、`default_for`、`Knockout`）。`pipeline::execute` が `Option<Knockout>` を受け取り、飛ばすケースは実行も記録もしない。`Plan.problem_tle_knockout`。条件は「AC 以外の結果が出たケースを含まない集合がある」と同じ（飛ばしたケースを含む集合は、その時点ですでに条件を満たさない）。
- **shadow 比較**: `tle_knockout` を選んだ提出は比べない（`SkipReason::TleKnockout`、`tle_knockout`）。shadow は全部のケースを実行するため。旧ジャッジの提出はどれも false。
- **e2e**: 問題 `knockout`（02 が TLE、03 が WA）と、問題で無効・合計の集合がある問題。提出 4 件（ノックアウトする、選ばない、問題で無効、合計でデフォルトの無効）。`ran` で実行したケースを確かめる。問題の `files` でテストケースのディレクトリを共有する。

## インタラクティブ
`problems.judge_type = 'interactive'` の問題は、提出と interactor をパイプでつないでジャッジする。judge（worker）は済ませた。backend と frontend は下の依頼（プロンプトは `docs/go-judge/Claude outputs/interactive-*-prompt.md`。リポジトリには入れない）。go-judge の挙動は gojudge-facts.md の「インタラクティブ」。**本番の順番**は deploy.md の 10（migration → judge-1 と judge-2 の worker のイメージ → backend と frontend）。**この worker は列が無いと問題の SELECT で失敗する**ので、migration より先に入れ替えない。worker の DB の権限は今のまま（problems の SELECT）。

### 結果の決め方（D5）
ケースごとに、提出（cmd 0）と interactor（cmd 1）を1回の `/run` で動かし、次の順で決める（`judge::method::interactive::decide`）。
1. **interactor の失敗 → IE**（通知が届く）: 終了コード 3（testlib の `_fail`）、Signalled、TLE、MLE、OLE（stderr が 64 KiB を超えて正常終了）、Dangerous Syscall、tout が上限（64 KiB）を超えた（go-judge は File Error にするが、やり直さない）。interactor の stderr はログに残す。
2. **提出の TLE / MLE**（D4 の max(time, runTime) と、メモリ上限）。提出の stdout はパイプなので OLE は普通は出ない（出ればここ）。
3. **interactor の WA**: 終了コード 0 以外で、stderr が `ok` で始まらない。tout の `MofeJudge::Status(QLE|OLE|WA)` があればそれ、無ければ WA。**interactor が SIGPIPE（Signalled 13）で終わったときも WA**（提出が先に終わって書けなくなった。interactor の失敗ではない）。
4. **提出の RE**（異常終了。interactor が ok と言ったときだけここに来る）。
5. **AC**（interactor の stderr が `ok` で始まる）。
- **点数**: tout の `MofeJudge::Score(n)`（checker の stdout と同じ規則。`testlib::interpret` に tout を stdout の位置で渡す）。testcase_results.score は通常の問題と同じ（TLE、MLE、RE は 0、IE は NULL、それ以外は Score か NULL）。WA でも Score があれば読む。
- **時間とメモリ**は提出の値だけ。wall（runTime）には interactor を待つ時間が入るので、interactor が遅いと提出が TLE になる（問題作成者向けの説明に書く）。
- interactor を先に終わらせた（WA と判断してすぐ終わる）ときは、読む提出は EOF、書き続ける提出は SIGPIPE（RE）になるが、3 が 4 より先なので WA。flush を忘れて両方が待つと、提出は clockLimit（TL + 1 s）で TLE、interactor は EOF で WA になり、2 が先なので TLE。

### interactor の起動と制限
- `./interactor in.txt out.txt ans.txt`（testlib の `registerInteraction` の形）。in.txt はテストケースの入力、ans.txt はテストケースの出力、out.txt は tout。interactor の stdin は提出の stdout、interactor の stdout は提出の stdin（`pipeMapping`）。
- interactor の制限は checker と同じ（CPU 10 s、wall 20 s、メモリ 1 GiB、procLimit 1、stackLimit = メモリ）。stderr は collector 64 KiB。tout は `copyOut: ["out.txt?"]`（作らなくてもよい）と `copyOutMax` 64 KiB（`request::TOUT_MAX`）。
- 提出の制限は通常の問題と同じ（cpuLimit TL + 0.2 s、clockLimit TL + 1 s、言語の procLimit）。stdin と stdout はパイプ（`files` は null）、stderr は `pipe: true` の collector 4 KiB（デバッグ提出では保存の上限まで。interactor の stderr は変えない）。
- **コンパイル**は checker と同じ（`[testlib]`、`program::ensure_program`、同じキャッシュ `cache/checker/<sha256>`）。`interactor_path` が NULL か空なら IE（Fatal）。`judge_type` が知らない値でも IE（backend が新しい方式を足したのに worker が古いとき）。
- **コア**: interactor は提出と同じコアで動かす（コアを貸さない）。10^5 往復の提出で、同じコアは x86_64（GitHub Actions、Intel Xeon Platinum 8573C、2 コア × 2 スレッド。gojudge-facts.yml https://github.com/mofecoder/mofe-judge-main/actions/runs/46840034393 ）で 440〜445 ms、別の物理コアは 2,442〜2,542 ms（Mac も 209〜218 ms と 2,676〜2,783 ms）。往復のたびに別のコアを起こすのが遅い。

### デバッグ提出のストリーム
- `user_stderr`、`interactor_stdout`（**tout の中身**。interactor の本当の stdout は提出へのパイプ）、`interactor_stderr`。tout を作らなかったときは空（size 0）、上限を超えたときは `error: capture`。
- **`user_stdout` は保存しない**。go-judge の `pipeMapping` の `proxy: true` と `name` でパイプの中身は取れる（`in` の側の cmd の `files[name]`）が、proxy はジャッジ結果を変える（interactor が先に終わっても提出が SIGPIPE にならずに書き続けて TLE になる）うえ、往復が約 10〜25 倍遅いので使わない。checker のストリームも無い。

### shadow 比較
変えない。旧ジャッジにインタラクティブは無い。shadow はどの提出も今の worker でジャッジし直すので、インタラクティブの問題の提出は新しい worker どうしの比較になる（ジャッジは決定的なので一致する）。backend が旧ジャッジの言語の提出を断る前に旧ジャッジが通常の問題としてジャッジした提出があれば、差分に出る。

### backend への依頼（backend のセッションが読む）
- **migration**: `problems.judge_type`（string、NOT NULL、デフォルト `batch`）、`problems.interactor_path`（string、NULL 可）。backend 033adeb（`db/migrate/20261202120000_add_interactive_to_problems.rb`）。API は 51c844d。
- **問題の更新**: `judge_type`（`batch` / `interactive`。それ以外は 422）を更新できる。`update_interactor` / `download_interactor`（`update_checker` と同じ形。`POST` / `GET /problems/:problem_id/interactor`、パスは `interactor_sources/<problem uuid>`、権限は checker と同じ）。
- **interactor の無いインタラクティブの問題**: 提出（通常、デバッグ）を 422「この問題は interactor が設定されていません。」にする（worker は IE にする）。judge_type を interactive に変えるのは interactor が無くてもできる（後から上げる）。
- **段階 3 のあいだ**（`MOFE_JUDGE_LANGUAGES=both`）: 旧ジャッジは judge_type を知らず、インタラクティブの問題への旧ジャッジの言語の提出を通常の問題としてジャッジしてしまう。インタラクティブの問題への旧ジャッジの言語の提出（通常、デバッグ）は 422「旧ジャッジの言語ではインタラクティブ問題に提出できません。」（TLE ノックアウトと同じ形）。旧ジャッジの言語の提出がある問題のリジャッジ（問題を interactive にした後）も旧ジャッジが誤ってジャッジするので、旧ジャッジの言語の提出を含むリジャッジを 422 で断る（段階 4 の後は不要）。
- **serializer**: 管理の問題に `judge_type` と `interactor_path`（または interactor があるか）、参加者の問題（task）に `judge_type`。`TestcaseResult::OUTPUT_STREAMS` に `interactor_stdout`、`interactor_stderr` を足す。
- テストケースの出力ファイルはインタラクティブでも要る（ans.txt。worker は入力と出力の両方を取ってくる）。使わない問題は空のファイルでよい。

### frontend への依頼（frontend のセッションが読む）
- 問題の編集画面（`EditJudgeCard.vue`）: 判定方式（通常 / インタラクティブ）の選択、interactor のアップロードとダウンロード。インタラクティブのときは checker の選択を隠し、下の「問題作成者向けの説明」をヘルプに出す。interactor が無ければ警告。
- 問題文の画面: 「インタラクティブ」の表示と、提出者向けの注意（出力のたびに flush する）。
- 提出フォーム: インタラクティブの問題では旧ジャッジの言語を選べない（理由を出す）。
- デバッグ提出の出力の表（`TestcaseResultsTable.vue`）: `interactor_stdout` は「interactor の出力（tout）」、`interactor_stderr` は「interactor stderr」。

### 問題作成者向けの説明（frontend のヘルプに使う）
- interactor は C++ と testlib で書く（コンパイルは checker と同じ g++ と testlib）。最初に `registerInteraction(argc, argv);` を呼ぶ。
  - `inf`: テストケースの入力ファイル。`ans`: テストケースの出力ファイル（使わなければ空でよいが、ファイルは必要）。
  - `ouf`: 提出の出力（`ouf.readInt()` などで読む）。`std::cout`: 提出への入力（**書くたびに `std::endl` か `fflush(stdout)` で flush する**）。
  - `tout`: 結果のファイル。点数は `tout << "MofeJudge::Score(" << n << ")" << std::endl;`、質問回数の超過は `tout << "MofeJudge::Status(QLE)" << std::endl;`（その後 `quitf(_wa, …)`）。
- 結果: `quitf(_ok, …)` で AC、`quitf(_wa, …)` で WA（tout の Status があればそれ）、`quitf(_fail, …)` は interactor の誤りとして IE（運営に通知される）。interactor が異常終了したり、CPU 10 秒・メモリ 1 GiB を超えたりしても IE。tout は 64 KiB まで。
- 提出が TLE / MLE ならそれが優先され、次に interactor の WA、提出の RE の順。提出が途中で終わって interactor が読めなくなった（EOF）、書けなくなったときも WA。
- 時間制限は提出の時間で、**interactor の処理を待つ時間も含む**。interactor は速く書く。
- 提出する人への注意: 出力のたびに flush する（C++ は `std::endl` か `fflush(stdout)`、Python は `print(…, flush=True)`）。flush しないと提出と interactor の両方が待ち続けて TLE になる。
- サンプル（秘密の数を当てる。in.txt は「n 秘密の数」、質問は 30 回まで）:
  ```cpp
  #include <iostream>
  #include "testlib.h"
  int main(int argc, char* argv[]) {
      registerInteraction(argc, argv);
      long long n = inf.readLong(), secret = inf.readLong();
      std::cout << n << std::endl;
      int q = 0;
      while (true) {
          std::string op = ouf.readToken("[?!]", "op");
          long long x = ouf.readLong(1, n, "x");
          if (op == "!") {
              if (x != secret) quitf(_wa, "expected %lld, found %lld", secret, x);
              quitf(_ok, "%d queries", q);
          }
          if (++q > 30) {
              tout << "MofeJudge::Status(QLE)" << std::endl;
              quitf(_wa, "too many queries");
          }
          std::cout << (secret < x ? "<" : secret > x ? ">" : "=") << std::endl;
      }
  }
  ```
  部分点にするときは、`quitf` の前に `tout << "MofeJudge::Score(" << score << ")" << std::endl;` を書く（テストケースセットの集計が合計などのとき）。

## 問題ごとのメモリ上限とメモリ予算
仕様は `docs/go-judge/memory-limit-judge.md`（2026-12-13）。デプロイは deploy.md の 12。
- **問題のメモリ上限**: `problems.execution_memory_limit`（MB、INT NOT NULL DEFAULT 1024。migration は backend の `20261212000000_add_execution_memory_limit_to_problems.rb`）。許すのは 512〜3072 MB の 128 MB 刻みで、Rails、Nuxt、Rust で同じ（`src/lang/request.rs` の `MEMORY_LIMIT_MB_*` と `memory_limit_from_mb`）。**1024 だけは互換性のため従来の `DEFAULT_MEMORY_LIMIT`（1,024,000 KiB）**、ほかは MB × 1 MiB。それ以外の値は問題の設定の異常として IE（`DbError::Data` → Fatal。上限なしの実行や、予約できない量の待ちを避ける）。`prepare_plan` が `RunLimits.memory_limit` にし、提出の実行（通常、インタラクティブの提出側、リジャッジ、shadow）と MLE の判定が同じ値を使う。結果の execution_memory は従来どおり KB。コードテスト、起動ベンチ、smoke の既定値（1,024,000 KiB）、コンパイルの 2 GiB、checker と interactor の 1 GiB は変えない。
- **メモリ予算**: 1 ホストに本番の worker 1 プロセスを前提に、予算（GiB）を 128 MiB の permit に分け（予算 × 8）、全 slot で 1 つの `tokio::sync::Semaphore` を共有する（`src/memory.rs`）。CorePool と go-judge の parallelism は今のまま。予算に入らないのは sandbox の fileId 用の /dev/shm（`SANDBOX_SHM_SIZE`）だけで、/w（128m）と /tmp（256m）は実行側のメモリに数えられる。
- **予約量**: ジョブ単位でピークを一括で予約し、実行中に追加で取らない。提出の分 n = ⌈上限 / 128 MiB⌉（1024 MB は 8、3072 MB は 24）。通常（checker 付き）は max(16, n)、インタラクティブは max(16, n + 8)（interactor 1 GiB が提出と同時に動く）、コードテストは 16。コンパイル（2 GiB）、提出、checker は順に動くので合算しない。最大は 3072 MB のインタラクティブの 32 permit（4 GiB）で、これが予算の下限。
- **予約の順番**: 提出は testcase_sets → 問題 → 予約 → `stage(Compiling)` → 言語、テストケース、ソース、判定用プログラム（`method_for`）→ コンパイル（追加のコアの借用）。待っている間は WJ / WR のまま（stage を書かない）。shadow も問題 → 予約 → `prepare_plan`。コードテストはコンパイルの前に予約する。ガードは `Plan`（コードテストは関数の中）が持ち、全ケースの実行が終わるまで返さない。どの終わり方（成功、エラー、lease の喪失、止める合図で future を捨てる）でもガードが捨てられて返る。
- **待っている間**: lease は延ばし続ける。`Cancel` は最初の理由を持つ watch にし、予約待ちと `select!` する。lease を失えば LostLease（何も書かない）、止める合図なら Retry（abandon）。取った直後にも確かめる。待っている間も slot のコアと evict の読み取りロックを持つので、`force_evict` の書き込み待ちが後の受付を遅らせうる。確保のときに judge_attempts が増えるので、待っている間に止めても試行を 1 回使う。待ち時間は `memory_wait_ms` として予約量、残り、総数とともにログに出す（`elapsed_ms` は待ち時間を含む。go-judge の実行時間は変わらない）。
- **起動時の検証**: `run` と `shadow` は予算（`MOFE_WORKER_MEMORY_BUDGET_GIB` か `[worker] memory_budget_gib`）と sandbox の shm（`MOFE_WORKER_SANDBOX_SHM_SIZE` か `[worker] sandbox_shm_size`。sandbox の `shm_size` と同じ表記）が無ければ起動しない（smoke、languages、shadow-report には要らない。worker 自身の /dev/shm では代用しない）。shm は単位なしをバイト、`k`・`kb` を KiB、`m`・`mb` を MiB、`g`・`gb` を GiB として読み、0、負、小数、桁あふれ、知らない単位は拒否する。予算は下限（4）以上、安全上限 floor((MemTotal − shm − 2 GiB) / GiB) 以下、permit の数が Semaphore の範囲内でなければ起動しない。ログに MemTotal、shm、予算、slot 数、既定の問題の最大並列数 min(slots, 総 permit ÷ 16) を出し、全 slot を使えなければ警告する。
- **標準構成**（ユーザーの決定）: 常駐（t2d-standard-2、8 GB、slot 1、shm 1g）は予算 4 GiB、コンテスト（t2d-standard-8、32 GB、slot 7、shm 2g）は 24 GiB。`deploy/setup.sh` は MemTotal と最終的な SANDBOX_SHM_SIZE から安全上限を出し、この 2 つは目標の値にする（入らなければ止まる）。ほかの構成は `.env` に書いた予算を確かめる（無ければ止まる）。
- **予算は共有されない**: worker と shadow を同じホストで別のプロセスとして同時に動かすと、それぞれが自分の予算で予約する。同時に流すなら合計がホストに入るように予算を下げる。

## e2e とテスト
- **e2e**（S7、S7c、S9c）: `tools/e2e.sh`（証明書を作り（`tools/gen-test-certs.sh`）、compose の起動とクリーンアップ）と `tools/e2e.py`（標準ライブラリだけ。DB は `docker compose exec mysql` の `mysql`（root）、GCS は fake-gcs の 4453 番、go-judge は 5051 番で fileId が残っていないことを見る）。ケースは `tests/e2e/cases.toml`（今 提出 34 件（TLE ノックアウトの 4 件、インタラクティブの 12 件を含む）、コードテスト 9 件。インタラクティブの問題は `judge_type`、`interactor`（`tests/e2e/interactors/`）、`interactor_path`）。worker は `images/worker/Dockerfile`（rust:1-trixie でビルドし debian:trixie-slim に languages.toml と置く。S9 の worker イメージの元）。e2e の webhook は compose の `webhook` サービス（`tools/e2e.py webhook`、`E2E_WEBHOOK_PORT` デフォルト 4460 の `GET /received`）。e2e.yml は `SANDBOX=prod`。DB は本番と同じく IP でつなぐので、compose.e2e.yaml の mysql に固定の IP（172.30.99.10。証明書の SAN もこの IP）を付ける。worker は手順書の当日 10 と同じ role と権限を持つ REQUIRE SSL のユーザー（seed が作る）で `verify_identity` の URL を使う（手順書の権限が足りていることも確かめられる）。shadow の読み取り専用のユーザーも REQUIRE SSL。
- **e2e の段**（S9c）: `SHADOW=1`（S9b）、`STOP=1`（ジャッジ中の worker を止める。Spot の回収の再現。`tests/e2e/sources/slow_compile.cpp` は constexpr の評価でコンパイルに約 16 秒（Mac）かかる）、`RESILIENCE=1`（ジャッジ中に `docker compose restart mysql`、`docker compose pause mysql` を 60 秒。worker が止まったままにならず、ジャッジし終えて heartbeat が戻ることを確かめる）。
- **結合テスト**（S6、S9c）: `tools/gen-test-certs.sh && docker compose -f compose.test.yaml up -d --wait` のあと `MOFE_TEST_DB_URL`、`MOFE_TEST_GCS_ENDPOINT` を付けて `cargo test`。環境変数が無ければ skip。worker.yml の integration は mysql:8.4 で db_lease、db_judge、db_tls、storage_gcs と `cargo sqlx prepare --check -- --all-targets`。

## 新旧の並行運用
- **方針**（ユーザーの決定）: 一度に置き換えず、しばらく旧ジャッジ（今のサーバ）と新しい worker（新しいサーバ）を両方本番で動かす。どちらがジャッジするかは `submissions.lang` で決める。サーバが別なので CPU などの取り合いは考えない。コンテストごとに分ける方式は作らない。
- **振り分け**: 旧ジャッジの `LANG_CMD` にある lang（= languages.toml の active な言語の alias。19 個）は旧ジャッジだけが取る。それ以外（新しい key、旧言語、未知の値）は新しい worker だけが取る（旧言語と未知の値は今と同じく IE になり、新しい worker が Discord に通知する）。それぞれ自分が実行できる言語の一覧から作るので、設定値を2か所に書かない。`tests/languages.rs` の `legacy_langs_match_legacy_judge` が、`legacy_langs()` と旧ジャッジの `LANG_CMD` のキー（main の src/lang_cmd.rs から写した定数）が集合として一致することを確かめる（並行運用中に alias を変えて振り分けが崩れないように）。
- **旧ジャッジ**: judge の `legacy/coexist`（main から分岐）。`src/repository.rs` の `get_submission` に `AND lang IN (…LANG_CMD のキー…)` を足し（`query_as` なので sqlx-data.json は変えない）、`update_status` で `updated_at = NOW(6)` も書く（S9a。下の「取り残した CP / WIP」）。ジャッジ用イメージ（cafecoder-docker-rs）、結果の書き方、CP にすることは変えない。sqlx 0.7.1 は `sqlx-data.json` を読まず `.sqlx/` も無いので、`SQLX_OFFLINE=true` ではビルドできない（main でも同じ）。ビルドは今までどおり `DATABASE_URL`（`.env`）のある環境で行う。Mac では `DATABASE_URL=mysql://root:root@127.0.0.1:3307/mofe_test cargo check`（compose.test.yaml、rustc 1.100.0）で警告 13 件（main と同じ）。
- **worker の `legacy_judge`**: `[worker] legacy_judge`（`MOFE_WORKER_LEGACY_JUDGE`、`true` / `false`、デフォルト false）。true なら `Db::excluding_langs(languages.legacy_langs())` で、`try_take_status`（WJ と WR）と `queue_snapshot`（ジャッジ待ちの詰まり）に `AND (? = '' OR FIND_IN_SET(lang, ?) = 0)` が効く（index `[status, updated_at]` の順に読んで飛ばす）。`try_reclaim` はトークンのある行（新しい worker が取った行）しか対象にしないので除かない。旧ジャッジの詰まりは今と同じく監視しない。FIND_IN_SET のため、languages.toml の alias の lang に `,` は使えない（`validate`）。
- **backend の `MOFE_JUDGE_LANGUAGES`**（`old` / `both` / `new`、デフォルト `old`。空も `old`、それ以外の値は起動時に ArgumentError）: 設定を忘れても今の本番と同じ動きになるようにデフォルトを old にした。
  - `old`: 新しい言語の項目を `active: false` にし（名前は引ける）、active な言語の alias ごとに旧ジャッジの項目を末尾に足す（`{ key: alias.lang, name: alias.name, mime: 持ち主の mime, active: true, legacy: true, libraries: alias.libraries, aliases: [], compile_command: alias.compile_command, run_command: alias.run_command }`）。alias のコマンドは旧ジャッジの `LANG_CMD` の compile / run（`Command::new` が足すリダイレクトを除く。compile が `:` の Text と dc は null）、ライブラリは S8 より前の languages.ts のもの（S9c で足した。ユーザーの決定。`legacy_langs_match_legacy_judge` がコマンドの一致も確かめる）。ジャッジには使わない。
  - `both`: 新しい言語（`legacy: false`）→ 旧ジャッジの項目（name に「【旧】」）の順。
  - `new`: 旧ジャッジの項目を足さない（S8 と同じ。全項目に `legacy: false`）。
  - `find_by_lang` は key を先に見るので、old と both のあいだは過去の提出も旧ジャッジの項目（both なら【旧】付き）として表示される。new にしたら S8 と同じく当時の名前。`submittable?` は active な項目の key のまま。
  - デバッグ提出で lang が旧ジャッジの項目なら 422「旧ジャッジの言語ではデバッグ提出できません。」（旧ジャッジは出力を保存しない）。順番は 403（権限）→ 422（言語）→ 422（旧ジャッジのデバッグ提出）。
  - テストでは `with_judge_languages(mode) { … }`（test/support/judge_languages_helper.rb）。手元では `MOFE_JUDGE_LANGUAGES=both docker compose up -d app`（compose.yaml が渡す）。
- **frontend**: `Language.legacy`。前回の言語は localStorage の `submitLang`（選んだ key。【旧】も含む）に書く（`lang` には書かない）。読むときは ① `submitLang` を key で引いて active ならそれ ② `submitLang`、`lang` の順に、legacy を除いて key か alias で引いた active な言語（`findCurrentLanguage`。前回の旧 innerName は新しい言語に読み替える。ユーザーの決定） ③ `lang` を key で引いて active ならそれ（old のとき） ④ `submitLang` の言語の旧ジャッジの項目（ロールバックで新しい言語が消えたとき） ⑤ 一覧の先頭。legacy の言語ではデバッグ提出のチェックボックスを無効にし、理由を出す。/languages は legacy の項目に「旧ジャッジでジャッジします。」と出し、その下に旧ジャッジのコマンドとライブラリを出す（コマンドが null なら行を出さない）。一覧の並びは backend の順。
- **ロックの競合**: 旧ジャッジの `FOR UPDATE` と新しい worker の UPDATE は互いに読んだ行をロックしうる。新しい worker は 1213 / 1205 をやり直し（S6）、旧ジャッジは失敗したら1秒後に取り直すので、今の作りで吸収できる。旧ジャッジは `judge_token` を書かないので lease の回収とは関わらない。リジャッジ（WR）も lang が変わらないので同じジャッジに行く。
- **旧ジャッジが取り残した CP / WIP**（S9a）: 旧ジャッジは確保で CP、コンパイルの後に WIP にし、ジャッジの途中でプロセスが止まると提出を CP / WIP のまま残す（今の本番にもありうる）。新しい worker は `judge_token` のある行しか回収しないので、誰も拾わない。
  - main の旧ジャッジは `updated_at` を書き換えないので、CP / WIP の `updated_at` は提出（またはリジャッジ）の時刻で、ジャッジ中のものと見分けられない。そこで **legacy/coexist では CP / WIP / IE にするときに `updated_at = NOW(6)` も書く**（ユーザーの決定。`update_status` だけ。ジャッジ用イメージ cafecoder-docker-rs が書く最終結果は変えない）。sqlx は接続時に `time_zone='+00:00'` にするので Rails と同じ UTC。CP / WIP はキュー（WJ / WR）に入らないので、確保の順番には影響しない。Rails は `testcases.created_at < submissions.updated_at` でジャッジするテストケースの数を数える（`submissions_controller.rb`）が、旧ジャッジは CP の直後にテストケースを読むので、むしろ実際にジャッジしたケースに近くなる（新しい worker も release で `updated_at` を書く）。
  - 段階 4 で、backend を `new` にして旧ジャッジの言語の WJ / WR が 0 件になったら、`status IN ('CP','WIP') AND judge_token IS NULL AND deleted_at IS NULL AND updated_at < UTC_TIMESTAMP(6) - INTERVAL 1 HOUR` を取り残しとみなす。手で流す SQL は `NOW()` ではなく `UTC_TIMESTAMP()` を使う（mysql クライアントのセッションはサーバの time_zone のまま）。1 時間は旧ジャッジの1件のジャッジの最長（コンパイル ＋ TL × テストケース数）より長くする。段階 1 の入れ替えより前から残っている行は `updated_at` が古いので、これに含まれる。
  - 取り残しは旧ジャッジが動いているうちに `status = 'WR'` に戻す（下のロールバックと同じ SQL を id で絞る。WR なら旧ジャッジが `testcase_results` を消してからジャッジし直す）。旧言語の取り残しは新しい worker が取って IE にする（今と同じ）。WR に戻しても同じ提出がまた取り残されたら、旧ジャッジが止まる原因の提出とみなして IE にする。
  - 旧ジャッジを止めてよいのは「旧ジャッジの言語の WJ / WR が 0 件、かつ `judge_token IS NULL` の CP / WIP が 0 件」になったとき。
- **ロールバックで旧ジャッジに渡す提出**（S9a）: 旧ジャッジが `testcase_results` を消すのは確保したときの status が WR のときだけ（`execute_task`）。新しい worker は `testcase_results` をテストケースごとに書き、止めるときは abandon で確保前の status（WJ / WR）に戻すので、WJ から取った提出は途中までの結果を残したまま WJ になる。そのため、新しい worker がジャッジに関わった旧ジャッジの言語の提出は、WJ ではなく WR にして渡す（手で `testcase_results` を消す手順を無くす）。新しい worker を止めた後、旧ジャッジを起動する前に流す:
  ```sql
  UPDATE submissions s
  SET    s.status = 'WR', s.judge_token = NULL, s.lease_until = NULL, s.judge_attempts = 0
  WHERE  s.deleted_at IS NULL
    AND  s.lang IN (…旧ジャッジの LANG_CMD のキー…)
    AND  (s.judge_token IS NOT NULL
          OR (s.status = 'WJ' AND EXISTS (SELECT 1 FROM testcase_results r WHERE r.submission_id = s.id)));
  ```
  `judge_token IS NOT NULL` はジャッジ中に強制終了した行、後ろの条件は abandon で WJ に戻った行。`updated_at` は変えない（キューの順番を保つ）。
- **切り替えの順番**は [cutover.md](cutover.md)（S9b。段階 1〜4 の前提の確認、操作、確かめる SQL、ロールバック）。

## shadow 比較とデプロイ
- **shadow サブコマンド**: `mofe-judge-worker shadow --from <id> --to <id> [--out <file>]`（`src/shadow/mod.rs`）。worker と同じ `build_judge`（`src/worker.rs`。go-judge を待ち、判定用プログラムのコンパイラのバージョンを取る）と `prepare_plan` / `execute`（`src/judge/pipeline.rs`）でジャッジし、結果の書き先だけ `ShadowReporter`（DB に書かない）にする。`Notifier::disabled()`、出力は保存しない。`register_worker`、ベンチマーク、heartbeat、evict はしない。slot は worker と同じ（`MOFE_SLOTS` か自動）。提出は 1,000 件ずつ id 順に読み、slot ごとにジャッジし、1件ごとに JSONL を1行書いて flush する（`--out` は追記、省くと標準出力。行の順は id 順とは限らない）。lease が無いので `Cancel` は Ctrl-C / SIGTERM だけに使い、ジャッジ中だったものは書かずにやめて「続きは --from N で再開する」を出す。**DB には書かない**ので、読み取り専用のユーザー（6 テーブルに SELECT だけ。deploy.md と `tools/e2e.py` の `shadow_grant_sql`）で動かす。
- **JSONL の形**は `src/shadow/mod.rs` の `ShadowLine`（`id`、`lang`、`key`、`problem_id`、`time_limit_ms`、`aggregate_min`、`skip`（`old_status` / `lang` / `testcases_changed`）、`error`、`old`（status、point、time_ms、memory_kb、cases）、`new`（同じものと `compile_error` の先頭 2,000 バイト。cases に name と score））。`error` は `JudgeError` の Retry と Fatal（go-judge や GCS の失敗）で、そのとき `new` は null。shadow-report も同じ型で読む。
- **shadow-report はサブコマンド**（`mofe-judge-worker shadow-report <jsonl>... [--accept <toml>]`、`src/shadow/report.rs`）。計画の `tools/shadow-report` から変えた: JSONL の型を共有でき、分け方の規則を `cargo test` で確かめられ、本番では worker のイメージだけで動く。ファイルは複数（`-` は標準入力）、同じ id は後のものを使う。出力は Markdown（件数、分類ごとの件数、「それ以外」の一覧、status の不一致の表、point だけの不一致、言語ごとの時間の比（旧と新の status が同じで、CE でも TLE でもなく、旧が 10 ms 以上の提出の 新 / 旧。件数、中央値、最大））。**「それ以外」が 1 件以上なら終了コード 1**。
- **受け入れのリスト**: `docs/go-judge/shadow-accepted.toml` の `[[accept]]`（`id`、`class` = `A1` / `A2` / `A3` / `A5` / `A7` / `min`、`reason`（空は不可）。同じ id を2回書けない）。「それ以外」の提出だけをその分類に移す（A5 はここでしか入らない）。リストにあるのに一致・別の分類だった、または JSONL に無い id は警告に出す。
- **e2e**: `SHADOW=1 tools/e2e.sh`（e2e.yml は常に `SHADOW: 1`）。verify の後に worker を止め、読み取り専用のユーザーで `shadow --from 1 --to 18` → `shadow-report -` を流し、終了コード 0、ジャッジした数 = IE 以外の数（17）、skip は IE の提出だけ、エラー 0、go-judge の fileId 0、`rows()`・`judge_workers`・`CHECKSUM TABLE` が変わらないことを確かめる。
- **worker のイメージ**: `ghcr.io/mofecoder/mofe-judge-worker:sha-<7桁>`。worker.yml の `image` job（check と integration の後、push のときだけ。feature/go-judge と main のたび、sha のタグだけで上書きしない。`linux/amd64`、`cache: type=gha,scope=worker`）。
- **デプロイの置き場所**: `deploy/compose.yaml`（sandbox、worker、shadow（profile））と `deploy/example/`。サーバでは `/opt/mofe-judge/compose.yaml` と `.env`。イメージは `.env` の `WORKER_TAG` と `SANDBOX_TAG`（リポジトリは `WORKER_REPO` / `SANDBOX_REPO` で変えられる）で指定する（計画の `WORKER_IMAGE` / `SANDBOX_IMAGE` から変えた: compose はタグの部分を切り出せないので、`MOFE_WORKER_IMAGE_TAG` を `worker:<WORKER_TAG>+sandbox:<SANDBOX_TAG>` で作るため）。worker はコア 0（`cpuset: "0"`）、sandbox は `SANDBOX_CPUSET`（コア 0 以外、slot のコアを含む）、`-parallelism=${GOJUDGE_PARALLELISM}`（slot 数）、`shm_size`（slot 数 × 128 MiB ＋ 512 MiB が目安）、go-judge のポートは公開しない。worker は `stop_grace_period: 60s`、sandbox は `restart: unless-stopped`、worker は `restart: always`（S9c。GCE の shutdown script の `docker compose stop` は「手で止めた」扱いになり、unless-stopped では VM が起動し直しても立ち上がらない）、ログは json-file 50 MB × 5。
- **シークレットのファイル**: `/etc/mofe-judge/`（root、600。`MOFE_ETC` で変えられる）に `worker.toml`、`gcs.json`、`gojudge.env`（`ES_AUTH_TOKEN` と `MOFE_GOJUDGE_AUTH_TOKEN` を同じ値で）、`shadow.env`（読み取り専用の `MOFE_DB_URL`）。ディレクトリごと worker と shadow に読み取り専用でマウントする。go-judge は `ES_AUTH_TOKEN` で `/run` と `/file` を守る（`/version` と `/config` は守らない。gojudge-facts.md）。
- **`languages legacy-langs [--sql]`**: 旧ジャッジの言語（`legacy_langs()`）を1行ずつ、`--sql` なら `'a','b',…` の1行で出す（cutover.md の SQL に使う）。`legacy_langs_match_legacy_judge` が旧ジャッジの `LANG_CMD` との一致を確かめている。

## インフラ
- **サーバ**: GCE の東京（asia-northeast1）の **t2d-standard-4**（4 vCPU = 物理コア 4、SMT なし）。worker はコア 0、slot はコア 1〜3 の **3 つ**（`SANDBOX_CPUSET=1-3`、`GOJUDGE_PARALLELISM=3`、`SANDBOX_SHM_SIZE=1g`。deploy/example/compose.env）。
- **2 台**: `judge-1` は **Spot**（回収されたら停止。`--instance-termination-action=STOP`）で常時動かす。`judge-2` は**オンデマンド**で止めておき、コンテストのときだけ起動する（accepting を 1 に戻して起動、終わったら accepting を 0 にしてジャッジ中が 0 件になってから止める。Healthchecks.io のチェックは止めている間は一時停止）。コンテスト中に judge-1 が回収されても judge-2 の 3 slot でジャッジは止まらない。
- **費用のための縮小**（ユーザーの決定、2026-12-08）: 常時動かす台を t2d-standard-4・60 GB（`judge-1`）から、**t2d-standard-2・30 GB の Spot（`judge-0`）** に入れ替える（1 日約 290 円 → 約 170 円の見込み）。slot は 1 つ（コア 1。`SANDBOX_CPUSET=1`、`GOJUDGE_PARALLELISM=1`）、キャッシュの上限は 8 GiB。混むときは judge-2（オンデマンド）を起動する。T2D に 3 コアは無い。
- **静的な外部 IP** を 2 つ（DB の ufw で 3306 をこの IP と旧ジャッジのプライベート IP だけに絞る）。GCE の受信は SSH だけ（できれば IAP から）。VM にはサービスアカウントを付けない（GCS のキーは `/etc/mofe-judge/gcs.json`）。
- **回収の後の起動**: Cloud Scheduler の HTTP ジョブ（`judge-1-keepalive`）が 5 分ごとに `instances.start` を呼ぶ（OAuth。`judge-starter` に judge-1 の `compute.instances.start` だけ）。意図して止めるときは先にジョブを pause する。
- **止まる順番**: shutdown script（`deploy/gce/shutdown.sh`。`docker compose stop -t 25 worker`）を dockerd より先に流すため、`google-shutdown-scripts.service` に `After=docker.service` の drop-in（`deploy/gce/google-shutdown-scripts.conf`）を置く。dockerd が先に止まる場合に備え、`/etc/docker/daemon.json` の `"shutdown-timeout": 25`（デフォルト 15 秒。`deploy/gce/daemon.json`）。worker は `restart: always`。本番での確認（回収の再現）は段階 2。
- **DB**: backend の VPS の MySQL 8.4 に、新ジャッジはインターネット越しに TLS（verify_identity、自前の CA）でつなぐ。旧ジャッジは ConoHa のプライベートネットワークで平文（sqlx 0.7.1 に TLS が無い）。
- **Cloudflare**: API のホスト名だけ proxy する（DNS はもともと Cloudflare）。DB とジャッジは通さない。

## 本番で確かめること
- 本番の `mysqldump --no-data`（移行の後）で `tools/dump-schema.sh --from` を流し、仮の schema.sql と差が無いか見て差し替える。
- GCE で、shutdown script が dockerd より先に流れ、Spot の回収（`gcloud compute instances stop`）でジャッジ中の提出がジャッジ待ちに戻り、5 分以内に起動し直してジャッジを続けること（cutover.md の段階 2）。
- judge-1 と judge-2 の bench_ms の差が小さいこと。
