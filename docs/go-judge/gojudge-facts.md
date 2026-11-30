# go-judge の実機検証の結果（S1）

- go-judge: **v1.14.2**（`criyle/go-judge:v1.14.2`。Mac で取得した latest の digest は `sha256:f364e32903a4ed8fb8cfb7cc365a8513ac5e7edafa864c34eff94e0ff9e26874`、2026-11-26 時点で latest = v1.14.2）
- 検証環境
  - Mac: Docker Desktop 29.9.3、linux/arm64、11 CPU、cgroup v2（`/config` の `cgroupType: 2`、controllers: cpu, cpuset, memory, pids）
  - x86_64: GitHub Actions `ubuntu-latest`（`.github/workflows/gojudge-facts.yml`）。AMD EPYC 9V74、4 CPU（2コア × 2スレッド）、cgroup v2、kernel 7.0.0-azure
- 手順: `cd experiments/gojudge && docker compose up -d --build && ./run.sh`。実際のレスポンスは `tests/fixtures/gojudge/` に保存した。
- 時間の値は Mac のものを判断に使わない。

| 項目 | 結果 | 環境 | Actions のログ |
|---|---|---|---|
| cpuSetLimit の書式 | `"3"`、`"2-3"`、`"2,4"`、`"0"` のどれも受け付け、`Cpus_allowed_list` がそのまま `3` / `2-3` / `2,4` / `0` になる（cpuset の list 形式）。**存在しない CPU を含むと Internal Error**（x86_64 は 4 CPU なので `"2,4"` が `failed to set cpuset limit: … numerical result out of range`、time 0）。slot は実在の CPU 番号から作ること | Mac, x86_64 | https://github.com/mofecoder/mofe-judge-main/actions/runs/45840622348 |
| collector を copyOutCached に指定 | できる。`files` の `{"name":"stdout"}` に対し `copyOutCached:["stdout"]` で `fileIds.stdout` が返る（fixture: `accepted_collector_cached.json`） | Mac | — |
| -parallelism の既定値 | CPU 数。Mac は 11（sleep 1 × 22 件で 2.2 秒）、x86_64 は 4（ログに `parallelism: 4`、sleep 1 × 8 件で 2.06 秒） | Mac, x86_64 | https://github.com/mofecoder/mofe-judge-main/actions/runs/45840622348 |
| copy-out の上限 | collector の `max: 67108864` で、64 MiB ちょうどは Accepted、64 MiB + 1 バイトは `Output Limit Exceeded`（`error` にも同じ文字列、exitStatus 0）。起動オプションの既定値は `-copy-out-limit 256 MiB`、`-output-limit 256 MiB`（POSIX rlimit） | Mac | — |
| stackLimit の既定値 | 指定なしでは環境ごとに違う: Mac 8 MiB、x86_64 16 MiB（`ulimit -s` = 8192 / 16384）。どちらでも 10^6 段の再帰（-O0）は `Signalled` / exitStatus 11（SIGSEGV）。`stackLimit` = メモリ上限（1 GiB）では `ulimit -s` = 1048576 になり Accepted。**stackLimit の指定は必須** | Mac, x86_64 | https://github.com/mofecoder/mofe-judge-main/actions/runs/45840622348 |
| メモリの値 | 単位はバイト。800 MiB を確保して触ると `memory: 840695808`（≒ 801.8 MiB。Mac と x86_64 で同じ値）。memoryLimit 512 MiB では `Memory Limit Exceeded` / exitStatus 9、`memory: 536887296`（上限 + 16 KiB。両環境で同じ） | Mac, x86_64 | https://github.com/mofecoder/mofe-judge-main/actions/runs/45840622348 |
| time と runTime | 単位はナノ秒。x86_64: Hello World は time 0.68 ms / runTime 0.57 ms。1 秒のビジーループは time ≒ runTime ≒ 1.001 s。`sleep 1` は time 0.85 ms / runTime 1.0009 s（D4 の max(time, runTime) が必要）。cpuLimit 0.5 s のビジーループは `Time Limit Exceeded` / exitStatus 9、time 0.501 s（超過の検出は約 1 ms 以内） | x86_64（Mac も同じ傾向） | https://github.com/mofecoder/mofe-judge-main/actions/runs/45840622348 |
| 再起動後の fileId | 消える。`/run` は **HTTP 404** で、本文は JSON 文字列 `"file does not exist with id \"…\": file not found"`（配列ではない）。ファイルの置き場所は `/dev/shm/go-judge`（`/config` の `fileStorePath`）なのでコンテナの再起動で消える | Mac | — |
| /cache の LocalFile | 読み取り専用マウントの `{"src":"/cache/in.txt"}` を stdin（`files[0]`）と copyIn の両方に使える。`-src-prefix` の既定は `[]`（制限なし）。本番では `-src-prefix=/cache` で絞るのがよい | Mac | — |
| Docker Desktop で動くか | 動く。cgroup v2 で memory（MLE）、cpu（TLE）、cpuset（Cpus_allowed_list）、pids が効く | Mac | — |
| インタラクティブ（pipeMapping）（S7） | 書式は `"pipeMapping":[{"in":{"index":0,"fd":1},"out":{"index":1,"fd":0}}, …]`（`in` の cmd の fd に書いたものが `out` の cmd の fd から読める）。パイプにつなぐ fd の `files` は `null`。結果の配列は渡した cmd の順（0 が提出、1 が interactor）。提出が TLE（`Time Limit Exceeded` / exitStatus 9）になると、interactor は EOF を読んで自分の判断で終わる（この実験の interactor は WA として終了コード 1、`Nonzero Exit Status`）。提出が途中で終了コード 1 で終わったときも同じく interactor は EOF。fixture: `interactive_pipe_{accepted,tle,re}.json`、リクエスト: `experiments/gojudge/requests/interactive_pipe*.json`（interactor と提出は `src/interactor.cpp`、`src/guess.cpp`） | Mac | — |
| collector の上限を超えたとき（S7 の後のレビュー） | プロセスは最後まで動き、出力は `max` + 1 バイトで切れ、`fileError` に `CollectSizeExceeded`。status が `Output Limit Exceeded` になるのは終了コード 0 のときだけで、copyOutCached の fileId は返る。`pipe` の無い collector はファイルに書かれてメモリに数えられ、約 128 MiB で書けなくなる。`"pipe": true` なら超えたぶんを捨てる（300 MiB 書いても memory 約 0.7 MB）。fixture: `compile_output_limit_exceeded_with_artifact.json`、`compile_nonzero_output_exceeded.json`、`run_stderr_exceeded.json`、`run_stderr_exceeded_nonzero.json`、`run_stdout_and_stderr_exceeded.json`（`run.sh` の 2b） | Mac（公式イメージ + g++、dev-sandbox） | — |
| デバッグ提出の出力の保存（S7b） | stderr の collector（`pipe: true`、`max` 1 MiB）に 2 MiB 書くと 1,048,577 バイトと `CollectSizeExceeded`。TLE、RE、MLE、OLE のどれでも stdout の fileId と stderr は返る。`GET /file/:id` には Content-Length が付く（OLE のときは `max` + 1 で元の大きさではない）。UTF-8 でないバイトは copyOut では U+FFFD、`GET /file` ではバイトのまま。fixture: `run_capture_{tle,mle,re,ole,stderr_1m,binary}.json`（`run.sh` の 2c） | Mac（公式イメージ + g++） | — |
| `/run` の途中で HTTP を切ったとき（S9c） | 中のプロセスはすぐ止まる（23 秒かかるビジーループを 3 秒目で切ると、1 秒後の `docker top` に残っていない。切らないときは実行中に見える）。プロセスが作るファイル（`copyOutCached: ["out?"]`）の fileId は作られない（35 秒後も `GET /file` は空）。**ただし collector（`{"name":"stdout","max":…}`）を `copyOutCached` に入れていると、切られてもその fileId は作られる**（2 秒後に `{"432KWJJN":"stdout"}`）。worker は止めるときに `/run` の future を捨て、残った fileId は次に起動したときに消す（decisions.md の「止め方」） | Mac（dev-sandbox、v1.14.2） | — |
| auth token（S9b） | `ES_AUTH_TOKEN` を読む（ログの Config に `AuthToken:[redacted]`）。トークンが無いか違うと `/run` と `/file` は **401**、`/version` と `/config` はトークンなしでも 200。正しい `Authorization: Bearer` で `/file` は 200 | Mac（dev-sandbox） | — |
| コードテストの出力（S10） | stdout（collector、`max` 64 MiB）と stderr（`"pipe": true`、`max` 64 MiB）の**両方を `copyOutCached` にでき**、Accepted、Nonzero Exit Status（exitStatus 3）、Signalled（exitStatus 11）、TLE、MLE、OLE のどれでも両方の fileId が返る。何も書かなくても fileId はあり、Content-Length 0。`GET /file/:id` の Content-Length は元の大きさ（stdout 2 MiB + 8、stderr 3 MiB）。上限を超えると `max` + 1（67,108,865）で `CollectSizeExceeded`、終了コード 0 なら `Output Limit Exceeded`。**stderr に 200 MiB 書いても memory は 0.75 MB**（pipe の collector はメモリに数えられない。pipe の無い stdout は 64 MiB + 1 で memory 67.9 MB）。sh の子が MLE で殺されると exitStatus は 137（sh の終了コード）。fixture: `code_test_{both,empty,re,signalled,tle,mle,stderr_over,stdout_over}.json`（`run.sh` の 2d） | Mac（dev-sandbox、v1.14.2） | — |

## その他に分かったこと
- 存在しないコマンドは `Internal Error`（`error: "execve: start: …: no such file or directory"`、runTime 0）。
- 終了コード非 0 は `Nonzero Exit Status`、`exitStatus` に終了コード。シグナルは `Signalled`、`exitStatus` にシグナル番号。
- 公式イメージ（Debian 13 trixie）には g++ も python3 も入っていない。`/opt` には `go-judge` と `mount.yaml` だけ。既定の mount.yaml では `/w` と `/tmp` が tmpfs 128 MiB、uid/gid 1536。
- `/version` は `buildVersion`、`platform` などの機能フラグを返す。
- `Dangerous Syscall` は v1.14 の status の1つ（seccomp で止められたとき）。S7 で enum に足した（実機ではまだ出していない）。
