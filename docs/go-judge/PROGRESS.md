# go-judge 移行の進捗
計画: https://claude.ai/artifact/EVmcFLHE92hJwVq6SuGj4t

| 段階 | 状態     | 完了日     | コミット                          |
|------|----------|------------|-----------------------------------|
| S0   | 完了     | 2026-11-26 | judge 6d8646b / backend 82d6b5f（master から分岐のみ） |
| S1   | 完了     | 2026-11-26 | judge 53d6d08 |
| S2   | 完了     | 2026-11-26 | judge 52a880c..a4576bc（記録はこの次のコミット） |
| S3   | 作業中   |            |                                   |
| S4   | 未着手   |            |                                   |
| S5   | 未着手   |            |                                   |
| S6   | 未着手   |            |                                   |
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
- x86_64（images.yml）は push の許可待ち。GCC 15.3.0、GHCR のタグと digest、ビルド時間、Actions の URL はここに書く。

## 次にやること
- S3: images.yml を Actions で動かし、gcc / sandbox のビルドと smoke を確かめる（S5 と並行可）。
