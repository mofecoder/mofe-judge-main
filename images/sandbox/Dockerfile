# 本番のサンドボックス（go-judge + 言語のツールチェーン）。linux/amd64 専用。
#   タグ: ghcr.io/mofecoder/mofe-judge-sandbox:<YYMM>
# worker はパスを知らない: コマンドと env は languages.toml、ライブラリのパスは /etc/ld.so.conf.d に置く。
#
# 言語ごとの stage で /opt/<言語> を作り、最後の stage へ COPY する。バージョンはすべて ARG。
# 各 stage の最後で --version などを実行して、壊れたツールチェーンを入れないようにする。
# 1つの stage だけ試す: docker buildx build --platform linux/amd64 --target <stage> images/sandbox
ARG GOJUDGE_VERSION=v1.14.2
ARG GCC_IMAGE=ghcr.io/mofecoder/mofe-toolchain-gcc:16.2.0
ARG DEBIAN_VERSION=trixie

FROM ${GCC_IMAGE} AS gcc

# ---- 共通の土台 ----
FROM debian:${DEBIAN_VERSION} AS fetch
SHELL ["/bin/bash", "-eo", "pipefail", "-c"]
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl xz-utils bzip2 unzip \
 && rm -rf /var/lib/apt/lists/*

# ソースからビルドする言語（Ruby、Perl）と、C 拡張をビルドする PyPy、Rust の crate、Nim の確認用。
FROM fetch AS build
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential pkg-config python3 \
      libyaml-dev libssl-dev zlib1g-dev libffi-dev libgmp-dev \
 && rm -rf /var/lib/apt/lists/*

# ---- Python（python-build-standalone）----
FROM fetch AS python
ARG PYTHON_VERSION=3.15.2
ARG PBS_RELEASE=20261201
ARG NUMPY_VERSION=2.5.5
ARG SCIPY_VERSION=1.18.1
ARG NETWORKX_VERSION=3.7
ARG SYMPY_VERSION=1.14.0
ARG SORTEDCONTAINERS_VERSION=2.4.0
ARG BITARRAY_VERSION=3.12.5
ARG AC_LIBRARY_PYTHON_REF=27fdbb7
RUN curl -fsSL "https://github.com/astral-sh/python-build-standalone/releases/download/${PBS_RELEASE}/cpython-${PYTHON_VERSION}+${PBS_RELEASE}-x86_64-unknown-linux-gnu-install_only_stripped.tar.gz" \
    | tar -xz -C /opt \
 && /opt/python/bin/python3 -m pip install --no-cache-dir --root-user-action=ignore \
      "numpy==${NUMPY_VERSION}" "scipy==${SCIPY_VERSION}" "networkx==${NETWORKX_VERSION}" "sympy==${SYMPY_VERSION}" \
      "sortedcontainers==${SORTEDCONTAINERS_VERSION}" "bitarray==${BITARRAY_VERSION}" \
      "https://github.com/not522/ac-library-python/archive/${AC_LIBRARY_PYTHON_REF}.tar.gz" \
 && /opt/python/bin/python3 -c 'import sys, numpy, scipy, networkx, sympy, sortedcontainers, bitarray, atcoder.dsu; print(sys.version, numpy.__version__, scipy.__version__)'

# ---- PyPy ----
# numpy は入れない: numpy 2.5.5 は PyPy 3.12-v8.0.1 でソースからビルドできない
# （pythoncapi_compat.h の PyFrame_GetCode などが PyPy の宣言と衝突する。decisions.md）。
FROM build AS pypy
ARG PYPY_VERSION=3.12-v8.0.1
ARG NETWORKX_VERSION=3.7
ARG SYMPY_VERSION=1.14.0
ARG SORTEDCONTAINERS_VERSION=2.4.0
ARG BITARRAY_VERSION=3.12.5
ARG AC_LIBRARY_PYTHON_REF=27fdbb7
RUN curl -fsSL "https://downloads.python.org/pypy/pypy${PYPY_VERSION}-linux64.tar.gz" | tar -xz -C /opt \
 && mv "/opt/pypy${PYPY_VERSION}-linux64" /opt/pypy \
 && /opt/pypy/bin/pypy3 -m ensurepip \
 && /opt/pypy/bin/pypy3 -m pip install --no-cache-dir --root-user-action=ignore \
      "networkx==${NETWORKX_VERSION}" "sympy==${SYMPY_VERSION}" \
      "sortedcontainers==${SORTEDCONTAINERS_VERSION}" "bitarray==${BITARRAY_VERSION}" \
      "https://github.com/not522/ac-library-python/archive/${AC_LIBRARY_PYTHON_REF}.tar.gz" \
 && /opt/pypy/bin/pypy3 -c 'import sys, networkx, sympy, sortedcontainers, bitarray, atcoder.dsu; print(sys.version)'

# ---- Java（Temurin）----
FROM fetch AS java
ARG JAVA_VERSION=27.0.1.1+4
RUN v="${JAVA_VERSION}"; major="${v%%.*}" \
 && mkdir /opt/java \
 && curl -fsSL "https://github.com/adoptium/temurin${major}-binaries/releases/download/jdk-${v/+/%2B}/OpenJDK${major}U-jdk_x64_linux_hotspot_${v/+/_}.tar.gz" \
    | tar -xz -C /opt/java --strip-components=1 \
 && rm -rf /opt/java/lib/src.zip /opt/java/man \
 && /opt/java/bin/java -version

# ---- Kotlin（実行は Java の stage の JDK）----
FROM fetch AS kotlin
ARG KOTLIN_VERSION=2.4.21
COPY --from=java /opt/java /opt/java
RUN curl -fsSL "https://github.com/JetBrains/kotlin/releases/download/v${KOTLIN_VERSION}/kotlin-compiler-${KOTLIN_VERSION}.zip" -o /tmp/k.zip \
 && unzip -q /tmp/k.zip -d /opt && mv /opt/kotlinc /opt/kotlin && rm /tmp/k.zip \
 && cd /tmp && printf 'fun main() { println("ok") }\n' > Main.kt \
 && PATH=/opt/java/bin:$PATH /opt/kotlin/bin/kotlinc Main.kt -include-runtime -d Main.jar \
 && /opt/java/bin/java -jar Main.jar && rm Main.kt Main.jar

# ---- Go ----
FROM fetch AS go
ARG GO_VERSION=1.27.4
RUN curl -fsSL "https://go.dev/dl/go${GO_VERSION}.linux-amd64.tar.gz" | tar -xz -C /opt \
 && rm -rf /opt/go/test /opt/go/api \
 && /opt/go/bin/go version

# ---- C#（.NET SDK、ac-library-csharp）----
FROM fetch AS csharp
ARG DOTNET_SDK_VERSION=11.0.100
# ICU を入れないので、SDK 自体も invariant globalization で動かす（languages.toml の env と同じ）。
ENV DOTNET_ROOT=/opt/dotnet NUGET_PACKAGES=/opt/csharp/nuget DOTNET_CLI_HOME=/tmp \
    DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_SKIP_FIRST_TIME_EXPERIENCE=1 \
    DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1
RUN mkdir /opt/dotnet \
 && curl -fsSL "https://builds.dotnet.microsoft.com/dotnet/Sdk/${DOTNET_SDK_VERSION}/dotnet-sdk-${DOTNET_SDK_VERSION}-linux-x64.tar.gz" \
    | tar -xz -C /opt/dotnet \
 && /opt/dotnet/dotnet --version
# サンドボックスの作業ディレクトリと同じ /w で restore する（obj/project.assets.json が /w/Main.csproj を指す）。
# テンプレートは restore 直後の Main.csproj と obj/ だけ。試しの publish はそのあとで行い、テンプレートには入れない。
WORKDIR /w
COPY csharp/Main.csproj /w/Main.csproj
RUN /opt/dotnet/dotnet restore \
 && mkdir -p /opt/csharp/template && cp -a Main.csproj obj /opt/csharp/template/ \
 && printf 'using AtCoder;\nvar d = new Dsu(2);\nd.Merge(0, 1);\nConsole.WriteLine(d.Same(0, 1));\n' > Main.cs \
 && /opt/dotnet/dotnet publish -c Release -o . --no-restore -p:UseSharedCompilation=false -nodeReuse:false \
 && ./Main && ls -la

# ---- Rust（公式の standalone installer、crate は rustc に --extern で渡す）----
FROM build AS rust
ARG RUST_VERSION=1.100.1
RUN curl -fsSL "https://static.rust-lang.org/dist/rust-${RUST_VERSION}-x86_64-unknown-linux-gnu.tar.xz" | tar -xJ -C /tmp \
 && "/tmp/rust-${RUST_VERSION}-x86_64-unknown-linux-gnu/install.sh" --prefix=/opt/rust --disable-ldconfig \
      --components=rustc,cargo,rust-std-x86_64-unknown-linux-gnu \
 && rm -rf /tmp/rust-* /opt/rust/share/doc /opt/rust/share/man \
 && /opt/rust/bin/rustc --version

FROM rust AS rust-deps
ENV PATH=/opt/rust/bin:$PATH CARGO_HOME=/tmp/cargo
WORKDIR /build
COPY rust/Cargo.toml rust/Cargo.lock rust/main.rs rust/gen-args.py /build/
RUN mkdir /opt/rust-deps && cargo build --release --locked -v 2>&1 | tee build.log \
 && python3 gen-args.py build.log /opt/rust-deps/deps > /opt/rust-deps/args \
 && cat /opt/rust-deps/args | head -8 \
 && printf 'use proconio::input;\nuse itertools::Itertools;\nfn main() {\n    input! { n: usize }\n    let mut d = ac_library::Dsu::new(n);\n    d.merge(0, 1);\n    println!("{}", (0..n).map(|i| d.leader(i)).join(" "));\n}\n' > /tmp/Main.rs \
 && /opt/rust/bin/rustc @/opt/rust-deps/args /tmp/Main.rs -o /tmp/Main && echo 3 | /tmp/Main \
 && rm -rf /build/target /tmp/cargo /tmp/Main*

# ---- Ruby（ソースからビルド。YJIT のために rustc を使う）----
FROM build AS ruby
ARG RUBY_VERSION=4.0.10
ARG RBTREE_VERSION=0.4.7
ARG SORTED_SET_VERSION=1.1.0
ARG AC_LIBRARY_RB_VERSION=1.2.0
COPY --from=rust /opt/rust /opt/rust
ENV PATH=/opt/rust/bin:$PATH
RUN curl -fsSL "https://cache.ruby-lang.org/pub/ruby/${RUBY_VERSION%.*}/ruby-${RUBY_VERSION}.tar.gz" | tar -xz -C /tmp \
 && cd "/tmp/ruby-${RUBY_VERSION}" \
 && ./configure --prefix=/opt/ruby --disable-install-doc --enable-yjit \
 && make -j"$(nproc)" && make install \
 && cd / && rm -rf /tmp/ruby-* \
 && /opt/ruby/bin/gem install --no-document \
      "rbtree:${RBTREE_VERSION}" "sorted_set:${SORTED_SET_VERSION}" "ac-library-rb:${AC_LIBRARY_RB_VERSION}" \
 && /opt/ruby/bin/ruby --yjit -e 'require "rbtree"; require "sorted_set"; require "ac-library-rb/dsu"; puts RUBY_DESCRIPTION'

# ---- Perl（ソースからビルド）----
FROM build AS perl
ARG PERL_VERSION=5.44.0
RUN curl -fsSL "https://www.cpan.org/src/5.0/perl-${PERL_VERSION}.tar.gz" | tar -xz -C /tmp \
 && cd "/tmp/perl-${PERL_VERSION}" \
 && ./Configure -des -Dprefix=/opt/perl -Dman1dir=none -Dman3dir=none \
 && make -j"$(nproc)" && make install \
 && cd / && rm -rf /tmp/perl-* \
 && /opt/perl/bin/perl -v | head -2

# ---- Raku（rakudo.org のバイナリ）----
FROM fetch AS raku
ARG RAKUDO_VERSION=2026.11-01
RUN curl -fsSL "https://rakudo.org/dl/rakudo/rakudo-moar-${RAKUDO_VERSION}-linux-x86_64-gcc.tar.gz" | tar -xz -C /opt \
 && mv "/opt/rakudo-moar-${RAKUDO_VERSION}-linux-x86_64-gcc" /opt/raku \
 && /opt/raku/bin/raku -v

# ---- Nim、Nim-ACL ----
FROM build AS nim
ARG NIM_VERSION=2.4.2
ARG NIM_ACL_REF=9c4232d
RUN curl -fsSL "https://nim-lang.org/download/nim-${NIM_VERSION}-linux_x64.tar.xz" | tar -xJ -C /opt \
 && mv "/opt/nim-${NIM_VERSION}" /opt/nim \
 && mkdir /opt/nim-acl \
 && curl -fsSL "https://github.com/zer0-star/Nim-ACL/archive/${NIM_ACL_REF}.tar.gz" \
    | tar -xz -C /opt/nim-acl --strip-components=1 \
 && cd /tmp && printf 'import atcoder/dsu\nvar d = initDSU(2)\ndiscard d.merge(0, 1)\necho d.same(0, 1)\n' > Main.nim \
 && /opt/nim/bin/nim cpp -d:release --hints:off --path:/opt/nim-acl/src --nimcache:/tmp/nimcache -o:Main Main.nim \
 && ./Main && rm -rf Main Main.nim /tmp/nimcache

# ---- Crystal ----
FROM fetch AS crystal
ARG CRYSTAL_VERSION=1.22.3
RUN curl -fsSL "https://github.com/crystal-lang/crystal/releases/download/${CRYSTAL_VERSION}/crystal-${CRYSTAL_VERSION}-1-linux-x86_64.tar.gz" | tar -xz -C /opt \
 && mv "/opt/crystal-${CRYSTAL_VERSION}-1" /opt/crystal \
 && /opt/crystal/bin/crystal --version

# ---- PHP（ソースからビルド。拡張は cli と、競技プログラミングで使うものだけ）----
# opcache は PHP 8.5 から組み込み。JIT は php.ini で有効にする（decisions.md の「言語」）。
FROM build AS php
ARG PHP_VERSION=8.6.0
RUN curl -fsSL "https://www.php.net/distributions/php-${PHP_VERSION}.tar.xz" | tar -xJ -C /tmp \
 && cd "/tmp/php-${PHP_VERSION}" \
 && ./configure --prefix=/opt/php --with-config-file-path=/opt/php/lib --disable-all \
      --enable-cli --disable-cgi --disable-phpdbg \
      --enable-bcmath --with-gmp --enable-ctype --enable-mbstring --disable-mbregex --enable-pcntl \
 && make -j"$(nproc)" && make install \
 && cd / && rm -rf /tmp/php-* /opt/php/include /opt/php/php/man /opt/php/lib/php/build \
 && printf '%s\n' 'memory_limit = -1' 'opcache.enable_cli = 1' 'opcache.jit = tracing' 'opcache.jit_buffer_size = 128M' \
      > /opt/php/lib/php.ini \
 && /opt/php/bin/php -v \
 && /opt/php/bin/php -r 'echo bcadd("1", "2"), " ", gmp_strval(gmp_pow(2, 100)), " ", mb_strlen("あい"), " ", function_exists("pcntl_fork") ? "fork" : "-", "\n"; var_dump(opcache_get_status()["jit"]["on"]);' \
 && ldd /opt/php/bin/php

# ---- JavaScript と TypeScript（Node.js の公式 tarball、ライブラリは package-lock.json で固定）----
# ライブラリは /opt/js/node_modules に置き、サンドボックスでは /node_modules に見せる（mount.yaml）。
# Node は作業ディレクトリ（/w）から親をさかのぼって node_modules を探すため。
FROM fetch AS node
ARG NODE_VERSION=26.14.0
RUN apt-get update && apt-get install -y --no-install-recommends libatomic1 && rm -rf /var/lib/apt/lists/* \
 && mkdir /opt/node \
 && curl -fsSL "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-x64.tar.xz" \
    | tar -xJ -C /opt/node --strip-components=1 \
 && /opt/node/bin/node --version
WORKDIR /opt/js
COPY js/package.json js/package-lock.json /opt/js/
RUN PATH=/opt/node/bin:$PATH npm ci --no-audit --no-fund \
 && rm -rf /root/.npm \
 && cd /tmp && printf 'const _ = require("lodash");\nconsole.log(_.sum([1, 2]));\n' > a.js \
 && cp -a /opt/js/node_modules /node_modules \
 && /opt/node/bin/node a.js \
 && printf 'import _ from "lodash";\nconst x: number = _.sum([1, 2]);\nconsole.log(x);\n' > Main.ts \
 && /opt/node/bin/node /node_modules/typescript/bin/tsc Main.ts --target esnext --module nodenext --moduleResolution nodenext --noEmitOnError --types node \
 && /opt/node/bin/node Main.js \
 && rm -rf /node_modules /tmp/a.js /tmp/Main.*

# ---- Swift（swift.org の debian13 の tarball）----
# ジャッジに要らないもの（lldb、sourcekit-lsp、docc、SwiftPM、clangd、Embedded Swift、静的リンク用の標準ライブラリ）は消す（decisions.md の「言語」）。
# 自己テストは最後のイメージと同じ条件（システムの gcc は無く、crt と libgcc は /opt/gcc）で行う。
FROM fetch AS swift
ARG SWIFT_VERSION=6.4.3
COPY --from=gcc /opt/gcc /opt/gcc
RUN apt-get update \
 && apt-get install -y --no-install-recommends binutils libc6-dev libcurl4t64 libedit2 libsqlite3-0 libxml2 libncurses6 libz3-4 tzdata \
 && rm -rf /var/lib/apt/lists/* \
 && echo /opt/gcc/lib64 > /etc/ld.so.conf.d/00-gcc.conf && ldconfig \
 && mkdir /opt/swift \
 && curl -fsSL "https://download.swift.org/swift-${SWIFT_VERSION}-release/debian13/swift-${SWIFT_VERSION}-RELEASE/swift-${SWIFT_VERSION}-RELEASE-debian13.tar.gz" \
    | tar -xz -C /opt/swift --strip-components=1 \
 && cd /opt/swift/usr \
 && rm -rf bin/lldb* bin/sourcekit-lsp bin/docc bin/swift-help bin/swift-format bin/repl_swift bin/clangd \
      bin/swift-package bin/swift-build bin/swift-run bin/swift-test bin/swift-sdk bin/swift-package-* bin/swift-experimental-sdk \
      bin/swift-build-sdk-interfaces bin/swift-build-tool bin/llvm-cov bin/llvm-profdata bin/llvm-objdump \
      lib/liblldb* lib/python3* lib/sourcekitd.framework lib/libsourcekitdInProc.so lib/libclang.so* \
      lib/swift/embedded lib/swift/pm lib/swift/FrameworkABIBaseline lib/swift_static \
      share/doc share/docc share/man share/swift/features.json \
 && du -sh /opt/swift \
 && cd /tmp && printf 'import Foundation\nprint(String(format: "%%d", 1 + 2))\n' > Main.swift \
 && /opt/swift/usr/bin/swiftc -O -DONLINE_JUDGE -Xclang-linker --gcc-toolchain=/opt/gcc Main.swift -o Main \
 && ./Main && ldd ./Main && ldd /opt/swift/usr/bin/swift-frontend \
 && rm -f Main Main.swift

# ---- Zig ----
FROM fetch AS zig
ARG ZIG_VERSION=0.17.1
RUN mkdir /opt/zig \
 && curl -fsSL "https://ziglang.org/download/${ZIG_VERSION}/zig-x86_64-linux-${ZIG_VERSION}.tar.xz" \
    | tar -xJ -C /opt/zig --strip-components=1 \
 && rm -rf /opt/zig/doc \
 && /opt/zig/zig version

# ---- clang（LLVM の公式のリリースの tarball から clang、lld、libc++ だけを取り出す）----
# apt.llvm.org はリリースブランチの最新のビルドしか残さず、パッチバージョンで固定できないため（decisions.md の「言語」）。
FROM fetch AS clang
ARG LLVM_VERSION=23.1.7
RUN apt-get update && apt-get install -y --no-install-recommends zstd && rm -rf /var/lib/apt/lists/* \
 && mkdir /opt/clang \
 && curl -fsSL "https://github.com/llvm/llvm-project/releases/download/llvmorg-${LLVM_VERSION}/LLVM-${LLVM_VERSION}-Linux-X64.tar.zst" \
    | zstd -dc --long=30 | tar -x -C /opt/clang --strip-components=1 --wildcards \
      '*/bin/clang' '*/bin/clang++' '*/bin/clang-[0-9]*' '*/bin/lld' '*/bin/ld.lld' \
      '*/lib/clang/*' '*/include/c++/*' '*/include/x86_64-unknown-linux-gnu/*' '*/lib/x86_64-unknown-linux-gnu/*' \
 && cd /opt/clang/lib/x86_64-unknown-linux-gnu && rm -rf cmake libarcher* libomp* libompd* \
 && ls libc++.so.1 libc++abi.so.1 \
 && /opt/clang/bin/clang --version | grep -F "clang version ${LLVM_VERSION}"

# ---- 本番のイメージ ----
FROM criyle/go-judge:${GOJUDGE_VERSION}
ARG AC_LIBRARY_TAG=v1.6
ARG TESTLIB_TAG=0.9.41

# - binutils、libc6-dev: gcc が使う as / ld、libc のヘッダと crt（C、C++、Fortran、Rust、Nim、Crystal のリンク）
# - dc: dc の提出
# - Ruby の拡張が使う実行時ライブラリ（libyaml、libssl、zlib、libffi、libgmp）
# - Crystal のリンクに使う開発用ライブラリ（-dev は上の実行時ライブラリも入れる）
# - Swift のコンパイラと Foundation、Node.js（libatomic1）が使う実行時ライブラリ
RUN apt-get update \
 && apt-get install -y --no-install-recommends binutils libc6-dev ca-certificates curl dc \
      libffi8 libpcre2-dev libevent-dev libgmp-dev libyaml-dev libssl-dev zlib1g-dev \
      libcurl4t64 libedit2 libsqlite3-0 libxml2 libncurses6 libz3-4 tzdata libatomic1 \
 && mkdir -p /opt/ac-library /opt/testlib \
 && curl -fsSL "https://github.com/atcoder/ac-library/archive/refs/tags/${AC_LIBRARY_TAG}.tar.gz" \
    | tar -xz -C /opt/ac-library --strip-components=1 --wildcards '*/atcoder' \
 && curl -fsSL "https://raw.githubusercontent.com/MikeMirzayanov/testlib/${TESTLIB_TAG}/testlib.h" -o /opt/testlib/testlib.h \
 && apt-get purge -y curl && apt-get autoremove -y && rm -rf /var/lib/apt/lists/*

COPY --from=gcc /opt/gcc /opt/gcc
COPY --from=python /opt/python /opt/python
COPY --from=pypy /opt/pypy /opt/pypy
COPY --from=java /opt/java /opt/java
COPY --from=kotlin /opt/kotlin /opt/kotlin
COPY --from=go /opt/go /opt/go
COPY --from=csharp /opt/dotnet /opt/dotnet
COPY --from=csharp /opt/csharp /opt/csharp
COPY --from=rust /opt/rust /opt/rust
COPY --from=rust-deps /opt/rust-deps /opt/rust-deps
COPY --from=ruby /opt/ruby /opt/ruby
COPY --from=perl /opt/perl /opt/perl
COPY --from=raku /opt/raku /opt/raku
COPY --from=nim /opt/nim /opt/nim
COPY --from=nim /opt/nim-acl /opt/nim-acl
COPY --from=crystal /opt/crystal /opt/crystal
COPY --from=php /opt/php /opt/php
COPY --from=node /opt/node/bin/node /opt/node/bin/node
COPY --from=node /opt/js/node_modules /opt/js/node_modules
COPY --from=swift /opt/swift /opt/swift
COPY --from=zig /opt/zig /opt/zig
COPY --from=clang /opt/clang /opt/clang
COPY clang/bits /opt/clang/include/bits

# libstdc++ / libgfortran と libc++ を、提出したプログラムが LD_LIBRARY_PATH なしで見つけられるようにする。
# 最後に、この stage の実行時ライブラリで動くことを確かめる（Ruby の拡張、Perl、Raku、dc、PHP、Swift、clang）。
RUN echo /opt/gcc/lib64 > /etc/ld.so.conf.d/00-gcc.conf \
 && echo /opt/clang/lib/x86_64-unknown-linux-gnu > /etc/ld.so.conf.d/01-clang.conf && ldconfig \
 && /opt/gcc/bin/g++ --version | head -1 \
 && /opt/php/bin/php -v | head -1 \
 && /opt/swift/usr/bin/swiftc --version \
 && cd /tmp && printf '#include <bits/stdc++.h>\n#include <atcoder/dsu>\nint main() { atcoder::dsu d(2); d.merge(0, 1); std::println("{}", d.same(0, 1)); }\n' > a.cpp \
 && /opt/clang/bin/clang++ -std=gnu++23 -O2 -stdlib=libc++ -fuse-ld=lld --gcc-toolchain=/opt/gcc -I/opt/clang/include -I/opt/ac-library a.cpp -o a \
 && ./a && rm -f a a.cpp && cd / \
 && /opt/ruby/bin/ruby -e 'require "psych"; require "openssl"; require "zlib"; require "fiddle"; require "rbtree"; puts RUBY_DESCRIPTION' \
 && /opt/perl/bin/perl -e 'print "perl $^V\n"' \
 && /opt/raku/bin/raku -e 'say "raku ", $*RAKU.compiler.version' \
 && echo '2 3 + p' | dc

COPY mount.yaml /opt/mount.yaml
# seccomp: go-judge のデフォルト（moby.yaml）に、Java、.NET、Crystal が使う syscall を足したもの（seccomp.yaml の先頭を参照）。
# seccomp-audit.yaml は止める代わりに記録するプロファイル（調べるときだけ -seccomp-conf=/opt/seccomp-audit.yaml で起動する）。
COPY seccomp.yaml /opt/seccomp.yaml
RUN sed 's/^default_action: errno$/default_action: log/' /opt/seccomp.yaml > /opt/seccomp-audit.yaml \
 && grep -q '^default_action: log$' /opt/seccomp-audit.yaml
ENV ES_SECCOMP_CONF=/opt/seccomp.yaml
