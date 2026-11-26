# 本番のサンドボックス（go-judge + 言語のツールチェーン）。linux/amd64 専用。
#   タグ: ghcr.io/mofecoder/mofe-judge-sandbox:<YYMM>
# S3: GCC（C、C++、Fortran）、AC Library、testlib。残りの言語は S4 で足す。
# worker はパスを知らない: コマンドと env は languages.toml、ライブラリのパスは /etc/ld.so.conf.d に置く。
ARG GOJUDGE_VERSION=v1.14.2
ARG GCC_IMAGE=ghcr.io/mofecoder/mofe-toolchain-gcc:15.3.0

FROM ${GCC_IMAGE} AS gcc

FROM criyle/go-judge:${GOJUDGE_VERSION}
ARG AC_LIBRARY_TAG=v1.5.1
ARG TESTLIB_TAG=0.9.41

# gcc が使う as / ld と、libc のヘッダと crt。
RUN apt-get update \
 && apt-get install -y --no-install-recommends binutils libc6-dev ca-certificates curl \
 && mkdir -p /opt/ac-library /opt/testlib \
 && curl -fsSL "https://github.com/atcoder/ac-library/archive/refs/tags/${AC_LIBRARY_TAG}.tar.gz" \
    | tar -xz -C /opt/ac-library --strip-components=1 --wildcards '*/atcoder' \
 && curl -fsSL "https://raw.githubusercontent.com/MikeMirzayanov/testlib/${TESTLIB_TAG}/testlib.h" -o /opt/testlib/testlib.h \
 && apt-get purge -y curl && apt-get autoremove -y && rm -rf /var/lib/apt/lists/*

COPY --from=gcc /opt/gcc /opt/gcc
# libstdc++ / libgfortran などを、提出したプログラムが LD_LIBRARY_PATH なしで見つけられるようにする。
RUN echo /opt/gcc/lib64 > /etc/ld.so.conf.d/00-gcc.conf && ldconfig \
 && /opt/gcc/bin/g++ --version | head -1

COPY mount.yaml /opt/mount.yaml
