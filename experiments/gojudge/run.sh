#!/usr/bin/env bash
# S1: go-judge の挙動を確かめる。compose で go-judge を起動してから実行する。
# 結果は out/ に保存する。RESTART=0 で再起動の検証を飛ばす。
set -euo pipefail
cd "$(dirname "$0")"
URL=${GOJUDGE_URL:-http://localhost:5050}
OUT=out
mkdir -p "$OUT"
rm -f "$OUT"/*.json "$OUT"/*.txt "$OUT"/*.http

wait_up() { for _ in $(seq 60); do curl -sf "$URL/version" >/dev/null && return 0; sleep 1; done; echo "go-judge が起動しない" >&2; exit 1; }
wait_up
curl -s "$URL/version" > "$OUT/version.json"
curl -s "$URL/config" > "$OUT/config.json" || true
{ uname -m; nproc 2>/dev/null || sysctl -n hw.ncpu; } > "$OUT/host.txt"

post() { # name body
  code=$(curl -s -o "$OUT/$1.json" -w "%{http_code}" -X POST "$URL/run" -H "Content-Type: application/json" --data-binary "$2"); echo "$code" > "$OUT/$1.http"
  printf '%-22s %s\n' "$1" "$(jq -c '[.[] | {status, exitStatus, time, runTime, memory, error, fileIds}]' "$OUT/$1.json" 2>/dev/null || head -c 200 "$OUT/$1.json")"
}

# 1. 実験用のバイナリをコンパイルし、fileId を得る
for p in hello busy recurse alloc interactor guess; do
  body=$(jq -n --rawfile src "src/$p.cpp" --arg p "$p" '{cmd:[{
    args:["/usr/bin/g++","-O2","-std=c++20","-o",$p,"a.cpp"], env:["PATH=/usr/bin:/bin"],
    files:[{content:""},{name:"stdout",max:65536},{name:"stderr",max:65536}],
    cpuLimit:20000000000, clockLimit:30000000000, memoryLimit:1073741824, procLimit:32,
    copyIn:{"a.cpp":{content:$src}}, copyOutCached:[$p]}]}')
  post "compile_$p" "$body"
done
id() { jq -r ".[0].fileIds.\"$1\"" "$OUT/compile_$1.json"; }
HELLO=$(id hello); BUSY=$(id busy); RECURSE=$(id recurse); ALLOC=$(id alloc); INTERACTOR=$(id interactor); GUESS=$(id guess)

req() { sed -e "s/@HELLO@/$HELLO/; s/@BUSY@/$BUSY/; s/@RECURSE@/$RECURSE/; s/@ALLOC@/$ALLOC/; s/@INTERACTOR@/$INTERACTOR/; s/@GUESS@/$GUESS/; s/@CACHED@/${CACHED:-}/" "requests/$1.json"; }

# 2. 1件ずつ動かす項目
for n in cpuset_3 cpuset_2t3 cpuset_2_4 cpuset_0 collector_cached output_67108864 output_67108865 \
         stack_default stack_eq_mem ulimit_default ulimit_eq_mem mem_800 mem_800_limit512 time_hello time_busy time_sleep tle_busy \
         cache_localfile re_exit1 nonexistent interactive_pipe interactive_pipe_tle interactive_pipe_re; do
  post "$n" "$(req $n)"
done
for n in cpuset_3 cpuset_2t3 cpuset_2_4 cpuset_0; do
  printf '  %s: %s\n' "$n" "$(jq -r '.[0].files.stdout // ""' "$OUT/$n.json" | grep Cpus_allowed_list || true)"
done

# 3. -parallelism: sleep 1 を (CPU 数 × 2) 件同時に送り、全体の時間を測る
now() { python3 -c 'import time;print(time.time())'; }
N=$(( $(sed -n 2p "$OUT/host.txt") * 2 ))
start=$(now)
for i in $(seq "$N"); do curl -s -X POST "$URL/run" -H 'Content-Type: application/json' --data-binary @requests/sleep.json > "$OUT/par_$i.txt" & done
wait
end=$(now)
echo "parallel: $N requests of sleep 1 -> $(echo "$end - $start" | bc) s" | tee "$OUT/parallelism.txt"
rm -f "$OUT"/par_*.txt

# 4. 再起動後の fileId
if [ "${RESTART:-1}" = 1 ]; then
  CACHED=$(jq -r '.[0].fileIds.stdout' "$OUT/collector_cached.json")
  post restart_before "$(req restart_fileid)"
  docker compose restart gojudge >/dev/null 2>&1
  wait_up
  post restart_after "$(req restart_fileid)"
fi

# 5. 後片付け: 作った fileId を消す（消せなくても続ける）
for f in $(curl -s "$URL/file" | jq -r 'keys[]? // empty'); do curl -s -X DELETE "$URL/file/$f" >/dev/null || true; done
echo done
