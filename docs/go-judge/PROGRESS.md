# go-judge 移行の進捗
計画: https://claude.ai/artifact/EVmcFLHE92hJwVq6SuGj4t

| 段階 | 状態     | 完了日     | コミット                          |
|------|----------|------------|-----------------------------------|
| S0   | 完了     | 2026-11-26 | judge 6d8646b / backend 82d6b5f（master から分岐のみ） |
| S1   | 作業中   |            |                                   |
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
- 詳細設計と違った項目: x86_64 の結果待ち。Mac では、再起動で fileId が消えたときの /run が HTTP 404 ＋ JSON 文字列で返ることを S2 のクライアントで扱う必要がある。

## 次にやること
- S1: feature/go-judge を push し、Actions の gojudge-facts を手動実行。x86_64 の項目（cpuset、parallelism、stack、memory、time）を facts に書き、ログ URL を残して S1 を完了にする。
