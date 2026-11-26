# go-judge 移行の進捗
計画: https://claude.ai/artifact/EVmcFLHE92hJwVq6SuGj4t

| 段階 | 状態     | 完了日     | コミット                          |
|------|----------|------------|-----------------------------------|
| S0   | 完了     | 2026-11-26 | judge 6d8646b / backend 82d6b5f（master から分岐のみ） |
| S1   | 完了     | 2026-11-26 | judge（S1 完了のコミット）         |
| S2   | 未着手   |            |                                   |
| S3   | 未着手   |            |                                   |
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

## 次にやること
- S2: worker の土台。gojudge のクライアントは tests/fixtures/gojudge/ を使ってテストする。
