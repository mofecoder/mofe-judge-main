#!/usr/bin/env python3
"""cargo build -v のログから、提出のコンパイルで使う rustc の引数ファイル（@file）を作る。

usage: gen-args.py <build.log> <deps_dir>

cargo が bin（main.rs）をコンパイルしたときの rustc のコマンドラインには、
Cargo.toml の [dependencies] すべての `--extern <名前>=<rlib か so>` と、
推移的な依存の置き場所（`-L dependency=<dir>`）が並ぶ。
`-L dependency=` の各ディレクトリの rlib と so を <deps_dir> に集め、
`--extern` をそのパスに読み替えて、1行に1引数で標準出力に書く。
（cargo 1.100 は成果物を crate ごとの build/<crate>/<hash>/out/ に置くので、1か所に集める。）
（cargo の JSON メッセージから選ぶと、同じ crate が feature 違いで2回ビルドされたときに
どちらを渡すか決められないため、cargo 自身が bin に渡したものをそのまま使う。）
"""

import os
import shlex
import shutil
import sys


def main() -> None:
    log, deps_dir = sys.argv[1], sys.argv[2]
    cmd = None
    with open(log, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line.startswith("Running `") and "--crate-name main " in line:
                cmd = shlex.split(line[len("Running `") : line.rindex("`")])
    if cmd is None:
        sys.exit("bin（main）の rustc のコマンドラインが見つかりません")

    os.makedirs(deps_dir, exist_ok=True)
    for i, a in enumerate(cmd):
        if a == "-L" and cmd[i + 1].startswith("dependency="):
            d = cmd[i + 1][len("dependency=") :]
            for f in os.listdir(d):
                # dylib は Mac で試すとき用
                if f.startswith("lib") and f.endswith((".rlib", ".so", ".dylib")):
                    shutil.copy2(os.path.join(d, f), os.path.join(deps_dir, f))

    externs = []
    for i, a in enumerate(cmd):
        if a == "--extern":
            name, _, path = cmd[i + 1].partition("=")
            if not path:
                continue
            dst = os.path.join(deps_dir, os.path.basename(path))
            shutil.copy2(path, dst)
            externs.append(f"{name}={dst}")
    if not externs:
        sys.exit("--extern が1つもありません")

    args = [
        "--edition",
        "2024",
        "-O",
        "-C",
        "codegen-units=1",
        "-L",
        f"dependency={deps_dir}",
    ]
    for e in sorted(externs):
        args += ["--extern", e]
    print("\n".join(args))


if __name__ == "__main__":
    main()
