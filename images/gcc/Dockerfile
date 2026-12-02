# GCC toolchain（C、C++、Fortran）を /opt/gcc にソースからビルドする。linux/amd64 専用。
#   タグ: ghcr.io/mofecoder/mofe-toolchain-gcc:<GCC_VERSION>
# 成果物は /opt/gcc だけ（FROM scratch）。sandbox イメージが COPY --from で取り込む。
# 実行時に必要なもの（binutils と libc6-dev）は sandbox イメージの側で入れる。
# gmp / mpfr / mpc / isl は download_prerequisites でツリー内に静的リンクし、/opt/gcc だけで動くようにする。
ARG DEBIAN_VERSION=trixie
FROM debian:${DEBIAN_VERSION}-slim AS build

ARG GCC_VERSION=16.2.0
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      build-essential ca-certificates curl bzip2 xz-utils file flex m4 \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /src
RUN curl -fsSL "https://ftp.gnu.org/gnu/gcc/gcc-${GCC_VERSION}/gcc-${GCC_VERSION}.tar.xz" | tar -xJ \
 && cd "gcc-${GCC_VERSION}" && ./contrib/download_prerequisites

# bootstrap はしない（Debian の gcc でビルドする）。CI の時間を約 1/3 にするため（decisions.md）。
RUN mkdir build && cd build \
 && "../gcc-${GCC_VERSION}/configure" \
      --prefix=/opt/gcc \
      --enable-languages=c,c++,fortran \
      --disable-multilib \
      --disable-bootstrap \
      --disable-nls \
      --enable-checking=release \
      --build=x86_64-linux-gnu --host=x86_64-linux-gnu --target=x86_64-linux-gnu \
 && make -j"$(nproc)" \
 && make install-strip \
 && /opt/gcc/bin/gcc --version && /opt/gcc/bin/gfortran --version

FROM scratch
COPY --from=build /opt/gcc /opt/gcc
