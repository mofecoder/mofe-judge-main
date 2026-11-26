# go-judge の実機検証の結果（S1）

- go-judge: **v1.14.2**（`criyle/go-judge:v1.14.2`。Mac で取得した latest の digest は `sha256:f364e32903a4ed8fb8cfb7cc365a8513ac5e7edafa864c34eff94e0ff9e26874`、2026-11-26 時点で latest = v1.14.2）
- 検証環境
  - Mac: Docker Desktop 29.9.3、linux/arm64、11 CPU、cgroup v2（`/config` の `cgroupType: 2`、controllers: cpu, cpuset, memory, pids）
  - x86_64: GitHub Actions `ubuntu-latest`（`.github/workflows/gojudge-facts.yml`）
- 手順: `cd experiments/gojudge && docker compose up -d --build && ./run.sh`。実際のレスポンスは `tests/fixtures/gojudge/` に保存した。
- 時間の値は Mac のものを判断に使わない。

| 項目 | 結果 | 環境 | Actions のログ |
|---|---|---|---|
| cpuSetLimit の書式 | `"3"`、`"2-3"`、`"2,4"`、`"0"` のどれも受け付け、`Cpus_allowed_list` がそのまま `3` / `2-3` / `2,4` / `0` になる（cpuset の list 形式） | Mac | 未確認（x86_64） |
| collector を copyOutCached に指定 | できる。`files` の `{"name":"stdout"}` に対し `copyOutCached:["stdout"]` で `fileIds.stdout` が返る（fixture: `accepted_collector_cached.json`） | Mac | — |
| -parallelism の既定値 | CPU 数（`-h` の表示も `default 11` = コンテナから見える CPU 数）。sleep 1 を 22 件同時に送ると 2.2 秒 = 11 件ずつ | Mac | 未確認（x86_64） |
| copy-out の上限 | collector の `max: 67108864` で、64 MiB ちょうどは Accepted、64 MiB + 1 バイトは `Output Limit Exceeded`（`error` にも同じ文字列、exitStatus 0）。起動オプションの既定値は `-copy-out-limit 256 MiB`、`-output-limit 256 MiB`（POSIX rlimit） | Mac | — |
| stackLimit の既定値 | 指定なしは 8 MiB（`ulimit -s` = 8192）。10^6 段の再帰（-O0）は `Signalled` / exitStatus 11（SIGSEGV）。`stackLimit` = メモリ上限（1 GiB）では `ulimit -s` = 1048576 になり Accepted。**stackLimit の指定は必須** | Mac | 未確認（x86_64） |
| メモリの値 | 単位はバイト。800 MiB を確保して触ると `memory: 840695808`（≒ 801.8 MiB。ページ単位の peak）。memoryLimit 512 MiB では `Memory Limit Exceeded` / exitStatus 9、`memory: 536887296`（上限 + 16 KiB 程度で止まる） | Mac | 未確認（x86_64） |
| time と runTime | 単位はナノ秒。Hello World: time 0.5 ms / runTime 0.35 ms。1 秒のビジーループ: time ≒ runTime ≒ 1.00 s。`sleep 1`: time 1.3 ms / runTime 1.004 s（D4 の max(time, runTime) が必要）。cpuLimit 0.5 s のビジーループは `Time Limit Exceeded` / exitStatus 9 | Mac（値は参考） | 未確認（x86_64） |
| 再起動後の fileId | 消える。`/run` は **HTTP 404** で、本文は JSON 文字列 `"file does not exist with id \"…\": file not found"`（配列ではない）。ファイルの置き場所は `/dev/shm/go-judge`（`/config` の `fileStorePath`）なのでコンテナの再起動で消える | Mac | — |
| /cache の LocalFile | 読み取り専用マウントの `{"src":"/cache/in.txt"}` を stdin（`files[0]`）と copyIn の両方に使える。`-src-prefix` の既定は `[]`（制限なし）。本番では `-src-prefix=/cache` で絞るのがよい | Mac | — |
| Docker Desktop で動くか | 動く。cgroup v2 で memory（MLE）、cpu（TLE）、cpuset（Cpus_allowed_list）、pids が効く | Mac | — |

## その他に分かったこと
- 存在しないコマンドは `Internal Error`（`error: "execve: start: …: no such file or directory"`、runTime 0）。
- 終了コード非 0 は `Nonzero Exit Status`、`exitStatus` に終了コード。シグナルは `Signalled`、`exitStatus` にシグナル番号。
- 公式イメージ（Debian 13 trixie）には g++ も python3 も入っていない。`/opt` には `go-judge` と `mount.yaml` だけ。既定の mount.yaml では `/w` と `/tmp` が tmpfs 128 MiB、uid/gid 1536。
- `/version` は `buildVersion`、`platform` などの機能フラグを返す。
