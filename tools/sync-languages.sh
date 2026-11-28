#!/bin/sh
# languages.json（`cargo run -- languages export-json languages.json` で作る）を backend にコピーする。
# 使い方: tools/sync-languages.sh <backend のリポジトリのパス>
set -eu
if [ $# -ne 1 ]; then
  echo "usage: $0 <backend のパス>" >&2
  exit 2
fi
root=$(cd "$(dirname "$0")/.." && pwd)
dest="$1/config"
if [ ! -d "$dest" ]; then
  echo "$dest がありません（backend のリポジトリのパスを渡してください）" >&2
  exit 1
fi
cp "$root/languages.json" "$dest/languages.json"
echo "$root/languages.json -> $dest/languages.json"
