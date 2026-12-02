# go-judge の実機検証用（docs/go-judge/gojudge-facts.md）。go-judge 公式イメージ（バージョン固定）に g++ と python3 を足しただけ。
ARG GOJUDGE_VERSION=v1.14.2
FROM criyle/go-judge:${GOJUDGE_VERSION}
RUN apt-get update && apt-get install -y --no-install-recommends g++ python3 && rm -rf /var/lib/apt/lists/*
