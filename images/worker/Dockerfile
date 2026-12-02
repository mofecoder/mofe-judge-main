# syntax=docker/dockerfile:1
# mofe-judge-worker のイメージ（e2e と ghcr.io/mofecoder/mofe-judge-worker:sha-<7桁> の元）。
#   docker build -f images/worker/Dockerfile -t mofe-judge-worker .
# sqlx は .sqlx/ を使ってオフラインでビルドする。languages.toml を同梱する（[worker] languages のデフォルトの場所）。
ARG RUST_VERSION=1
ARG DEBIAN_VERSION=trixie

FROM rust:${RUST_VERSION}-${DEBIAN_VERSION} AS build
WORKDIR /src
ENV SQLX_OFFLINE=true
COPY Cargo.toml Cargo.lock ./
COPY .sqlx .sqlx
COPY src src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bin mofe-judge-worker \
 && cp target/release/mofe-judge-worker /usr/local/bin/

FROM debian:${DEBIAN_VERSION}-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/mofe-judge-worker /usr/local/bin/mofe-judge-worker
COPY languages.toml /usr/local/share/mofe-judge/languages.toml
ENTRYPOINT ["mofe-judge-worker"]
CMD ["run"]
