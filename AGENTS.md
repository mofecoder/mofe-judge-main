# Repository Guidelines

## リポジトリ構成

MofeJudge の Rust ワーカーは、MySQL から提出とコードテストを確保し、go-judge でコンパイル・実行して結果を記録します。CLI は `src/main.rs`、ワーカーの制御は `src/worker.rs`、ジャッジと採点は `src/judge/`、DB と GCS へのアクセスはそれぞれ `src/db/` と `src/storage/` にあります。言語定義は `languages.toml`、コンテナ定義とツールチェーン関連ファイルは `images/`、デプロイ設定は `deploy/`、設計・運用資料は `docs/go-judge/` にあります。

## ビルドとローカル開発

- Rust 1.94 以上を使い、リポジトリのルートで `cargo build` を実行してワーカーをビルドします。
- `cargo run -- languages check languages.toml` で言語定義を検証します。変更後は `cargo run -- languages export-json languages.json` でバックエンド向けの一覧を再生成します。
- `docker compose -f compose.dev.yaml up -d --build` で C++ と Python 用の開発サンドボックスをポート 5050 で起動します。`cargo run -- smoke --gojudge http://localhost:5050 --lang cpp23,python` で動作を確認します。
- バックエンドと連携してローカルで開発する際は、`MOFE_GCS_ENDPOINT` に fake GCS の URL を設定し、本番バケットへの接続を防ぎます。

## コーディングスタイル

Rust のインデントには半角スペース 4 つを使います。ファイル名と関数名は `snake_case`、型名は `UpperCamelCase` にします。`cargo fmt --check` と `cargo clippy --all-targets -- -D warnings` を実行してください。シェルスクリプトや Python の変更には、README に記載の ShellCheck と Ruff のコマンドを使います。

## テスト

`#[test]` または `#[tokio::test]` を使い、`retries_server_errors` のように確認する挙動が分かる名前を付けます。結合テストは `tests/`、フィクスチャは `tests/fixtures/`、言語別のスモークテストは `tests/smoke/<key>/` に置きます。通常は `cargo test` を実行し、言語定義に絞って確認する場合は `cargo test --test languages` を使います。

MySQL と GCS が必要なテストは既定でスキップされます。実行するには、`tools/gen-test-certs.sh` で証明書を生成し、`docker compose -f compose.test.yaml up -d --wait` でサービスを起動します。README の手順に従って `MOFE_TEST_DB_URL` と `MOFE_TEST_GCS_ENDPOINT` を設定し、`cargo test` を実行してください。`SANDBOX=dev tools/e2e.sh` で `tests/e2e/cases.toml` の E2E ケースを実行できます。SQLx のクエリを変更したら、`DATABASE_URL` にテスト DB を指定し、`cargo sqlx prepare -- --all-targets` で `.sqlx/` を更新します。

## コミットとプルリクエスト

最近の履歴に合わせ、`lint:` や `言語:` のように変更箇所が分かる接頭辞を付け、コミットの件名に変更内容を具体的に書きます。プルリクエストには変更内容と理由、実施した確認、関連する Issue へのリンクを記載します。バックエンドのスキーマやサンドボックスイメージに依存する変更があれば明記してください。
