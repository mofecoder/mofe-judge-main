# mofe-judge-worker

MofeJudge の判定 worker。go-judge（https://github.com/criyle/go-judge）にコンパイルと実行を任せる。
移行の計画と進捗は `docs/go-judge/` を参照。

```console
$ cargo run -- languages check languages.toml
$ docker compose -f compose.dev.yaml up -d --build
$ cargo run -- smoke --gojudge http://localhost:5050 --lang cpp23,python
```
