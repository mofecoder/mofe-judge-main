# 開発用のサンドボックス: go-judge 公式イメージに apt の g++、gfortran、python3 を足し、
# 本番のサンドボックス（S3〜S5）と同じパス（/opt/gcc、/opt/python、/opt/ac-library、/opt/testlib）に見せる。
# multi-arch（linux/amd64, linux/arm64）でビルドできること。
ARG GOJUDGE_VERSION=v1.14.2
FROM criyle/go-judge:${GOJUDGE_VERSION}

ARG AC_LIBRARY_TAG=v1.5.1
ARG TESTLIB_TAG=0.9.41

RUN apt-get update \
 && apt-get install -y --no-install-recommends g++ gfortran python3 ca-certificates curl \
 && mkdir -p /opt/gcc/bin /opt/python/bin /opt/ac-library /opt/testlib \
 && ln -s /usr/bin/g++ /opt/gcc/bin/g++ \
 && ln -s /usr/bin/gcc /opt/gcc/bin/gcc \
 && ln -s /usr/bin/gfortran /opt/gcc/bin/gfortran \
 && ln -s /usr/bin/python3 /opt/python/bin/python3 \
 && curl -fsSL "https://github.com/atcoder/ac-library/archive/refs/tags/${AC_LIBRARY_TAG}.tar.gz" \
    | tar -xz -C /opt/ac-library --strip-components=1 --wildcards '*/atcoder' \
 && curl -fsSL "https://raw.githubusercontent.com/MikeMirzayanov/testlib/${TESTLIB_TAG}/testlib.h" -o /opt/testlib/testlib.h \
 && apt-get purge -y curl && apt-get autoremove -y && rm -rf /var/lib/apt/lists/*

# 公式の mount.yaml は /opt をサンドボックスに見せないので、使うディレクトリだけ読み取り専用で足す。
RUN for d in gcc python ac-library testlib; do \
      printf '  - type: bind\n    source: /opt/%s\n    target: /opt/%s\n    readonly: true\n' "$d" "$d" > /tmp/m; \
      sed -i '/^  # work dir/e cat /tmp/m' /opt/mount.yaml; \
    done \
 && rm /tmp/m && grep -c '/opt/' /opt/mount.yaml
