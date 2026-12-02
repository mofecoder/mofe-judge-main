#!/usr/bin/env bash
# go-judge の挙動を確かめる（docs/go-judge/gojudge-facts.md）。compose で go-judge を起動してから実行する。
# 結果は out/ に保存する。RESTART=0 で再起動の検証を飛ばす。
# 5050 番が使われているときは GOJUDGE_PORT=5060 docker compose up -d --build と GOJUDGE_URL=http://localhost:5060 で動かす。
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
for p in hello busy recurse alloc interactor guess itr12 sub12; do
  body=$(jq -n --rawfile src "src/$p.cpp" --arg p "$p" '{cmd:[{
    args:["/usr/bin/g++","-O2","-std=c++20","-o",$p,"a.cpp"], env:["PATH=/usr/bin:/bin"],
    files:[{content:""},{name:"stdout",max:65536},{name:"stderr",max:65536}],
    cpuLimit:20000000000, clockLimit:30000000000, memoryLimit:1073741824, procLimit:32,
    copyIn:{"a.cpp":{content:$src}}, copyOutCached:[$p]}]}')
  post "compile_$p" "$body"
done
id() { jq -r ".[0].fileIds.\"$1\"" "$OUT/compile_$1.json"; }
HELLO=$(id hello); BUSY=$(id busy); RECURSE=$(id recurse); ALLOC=$(id alloc); INTERACTOR=$(id interactor); GUESS=$(id guess); ITR=$(id itr12); SUB=$(id sub12)

req() { sed -e "s/@HELLO@/$HELLO/; s/@BUSY@/$BUSY/; s/@RECURSE@/$RECURSE/; s/@ALLOC@/$ALLOC/; s/@INTERACTOR@/$INTERACTOR/; s/@GUESS@/$GUESS/; s/@ITR@/$ITR/; s/@SUB@/$SUB/; s/@CPU_A@/${CPU_A:-1}/g; s/@CPU_B@/${CPU_B:-2}/g; s/@CACHED@/${CACHED:-}/" "requests/$1.json"; }

# 2. 1件ずつ動かす項目
for n in cpuset_3 cpuset_2t3 cpuset_2_4 cpuset_0 collector_cached output_67108864 output_67108865 \
         stack_default stack_eq_mem ulimit_default ulimit_eq_mem mem_800 mem_800_limit512 time_hello time_busy time_sleep tle_busy \
         cache_localfile re_exit1 nonexistent interactive_pipe interactive_pipe_tle interactive_pipe_re; do
  post "$n" "$(req $n)"
done
for n in cpuset_3 cpuset_2t3 cpuset_2_4 cpuset_0; do
  printf '  %s: %s\n' "$n" "$(jq -r '.[0].files.stdout // ""' "$OUT/$n.json" | grep Cpus_allowed_list || true)"
done

# 2b. collector の上限を超えたとき
#   compile_warn: -Wall -Wextra の警告が 64 KiB を超えるが、コンパイルは成功する
#   compile_warn_error: 同じ警告に加えてエラーで失敗する
#   stderr_1m*: 実行で stderr（上限 4 KiB）に 1 MiB を書く
warn_src() { python3 -c 'import sys
lines = [f"int f{i}(int a){{int unused{i}; return a;}}" for i in range(1500)]
print("\n".join(lines + [sys.argv[1]]))' "$1"; }
compile_warn() { jq -n --rawfile src /dev/stdin '{cmd:[{
  args:["/usr/bin/g++","-O2","-std=c++20","-Wall","-Wextra","-o","Main","Main.cpp"], env:["PATH=/usr/bin:/bin"],
  files:[{content:""},{name:"stdout",max:65536},{name:"stderr",max:65536}],
  cpuLimit:30000000000, clockLimit:30000000000, memoryLimit:2147483648, stackLimit:2147483648, procLimit:128,
  copyIn:{"Main.cpp":{content:$src}}, copyOut:["stdout","stderr"], copyOutCached:["Main"]}]}'; }
post compile_warn "$(warn_src '#include <cstdio>
int main(){ std::puts("ok"); }' | compile_warn)"
post compile_warn_error "$(warn_src 'int main(){ return undefined_x; }' | compile_warn)"
for n in stderr_1m stderr_1m_pipe stderr_1m_exit3 stderr_1m_stdout_over; do
  post "$n" "$(req $n)"
done
for n in compile_warn compile_warn_error stderr_1m stderr_1m_pipe stderr_1m_exit3 stderr_1m_stdout_over; do
  printf '  %s: fileError=%s stderr=%s bytes\n' "$n" "$(jq -c '.[0].fileError' "$OUT/$n.json")" "$(jq -r '.[0].files.stderr | length' "$OUT/$n.json")"
done

# 2c. デバッグ提出の出力の保存
#   stderr の collector（pipe: true）の max を 1 MiB にしたときと、TLE / RE / MLE / OLE のときに
#   stdout の fileId（copyOutCached）と stderr が返るか。stdout は GET /file で読み、Content-Length を見る。
#   capture_binary は UTF-8 でないバイトが stderr（JSON の文字列）と stdout（GET /file）でどうなるか。
for n in capture_stderr_2m capture_tle capture_re capture_signalled capture_mle capture_ole capture_binary; do
  post "$n" "$(req $n)"
  sid=$(jq -r '.[0].fileIds.stdout // empty' "$OUT/$n.json")
  if [ -n "$sid" ]; then
    curl -s -D "$OUT/$n.stdout.headers" -o "$OUT/$n.stdout.bin" "$URL/file/$sid"
    clen=$(tr -d '\r' < "$OUT/$n.stdout.headers" | awk -F': ' 'tolower($1)=="content-length"{print $2}')
    ctype=$(tr -d '\r' < "$OUT/$n.stdout.headers" | awk -F': ' 'tolower($1)=="content-type"{print $2}')
    printf '  %s: stdout fileId=%s content-length=%s content-type=%s bytes=%s\n' "$n" "$sid" "${clen:-なし}" "${ctype:-なし}" "$(wc -c < "$OUT/$n.stdout.bin" | tr -d ' ')"
  else
    printf '  %s: stdout fileId なし\n' "$n"
  fi
  printf '  %s: fileError=%s stderr=%s bytes（UTF-8）\n' "$n" "$(jq -c '.[0].fileError' "$OUT/$n.json")" "$(jq -j '.[0].files.stderr // ""' "$OUT/$n.json" | wc -c | tr -d ' ')"
done
printf '  capture_binary: stderr=%s stdout=%s\n' "$(jq -j '.[0].files.stderr' "$OUT/capture_binary.json" | od -An -tx1 | tr -s ' ')" "$(od -An -tx1 < "$OUT/capture_binary.stdout.bin" | tr -s ' ')"

# 2d. コードテスト
#   stdout（collector）と stderr（pipe: true、max 64 MiB）の両方を copyOutCached にし、GET /file の Content-Length が
#   元の大きさか、上限を超えたとき（stderr 200 MiB、stdout 64 MiB + 1）の大きさ、stderr がメモリに数えられないかを見る。
for n in codetest_both codetest_empty codetest_stderr_over codetest_stdout_over codetest_re codetest_signalled codetest_tle codetest_mle; do
  post "$n" "$(cat requests/$n.json)"
  for s in stdout stderr; do
    fid=$(jq -r ".[0].fileIds.$s // empty" "$OUT/$n.json")
    if [ -n "$fid" ]; then
      curl -s -D "$OUT/$n.$s.headers" -o "$OUT/$n.$s.bin" "$URL/file/$fid"
      clen=$(tr -d '\r' < "$OUT/$n.$s.headers" | awk -F': ' 'tolower($1)=="content-length"{print $2}')
      printf '  %s %s: content-length=%s bytes=%s\n' "$n" "$s" "${clen:-なし}" "$(wc -c < "$OUT/$n.$s.bin" | tr -d ' ')"
    else
      printf '  %s %s: fileId なし\n' "$n" "$s"
    fi
  done
  printf '  %s: memory=%s fileError=%s\n' "$n" "$(jq '.[0].memory' "$OUT/$n.json")" "$(jq -c '.[0].fileError' "$OUT/$n.json")"
done

# 2e. インタラクティブ
#   interactor は本番と同じ `./itr in.txt out.txt ans.txt`。tout（out.txt）を copyOut の "out.txt?" と copyOutMax 64 KiB で受け取る。
#   interactor が先に終わったとき、flush を忘れたとき、pipeMapping の proxy（name、max）でパイプの中身を取れるか、
#   10^5 往復の提出で interactor を同じコアに置くか別のコアに置くか（runTime を比べる。判断は x86_64）。
# 別のコアは CPU_A と物理コアが違うもの（Linux の sysfs で選ぶ。無ければ 2）。
CPU_A=1
CPU_B=2
if [ -r /sys/devices/system/cpu/cpu1/topology/thread_siblings_list ]; then
  sib=$(cat /sys/devices/system/cpu/cpu1/topology/thread_siblings_list)
  for c in $(seq 2 $(( $(nproc) - 1 ))); do
    case ",$(echo "$sib" | tr '-' ',')," in *",$c,"*) ;; *) CPU_B=$c; break ;; esac
  done
  echo "S12 cores: A=$CPU_A B=$CPU_B (cpu1 siblings: $sib)" | tee "$OUT/s12_cores.txt"
fi
for n in ac tout_big tout_none early_read early_flood flood noflush user_exit_sigpipe proxy proxy_max proxy_early_flood proxy_noflush proxy_busy; do
  post "interactive_pipe_s12_$n" "$(req interactive_pipe_s12_$n)"
  printf '  %s: files0=%s files1=%s fileError1=%s\n' "$n" \
    "$(jq -c '.[0].files | with_entries(.value |= (if length > 80 then (.[:80] + "…(\(length))") else . end))' "$OUT/interactive_pipe_s12_$n.json")" \
    "$(jq -c '.[1].files | with_entries(.value |= (if length > 80 then (.[:80] + "…(\(length))") else . end))' "$OUT/interactive_pipe_s12_$n.json")" \
    "$(jq -c '.[1].fileError' "$OUT/interactive_pipe_s12_$n.json")"
done
for i in 1 2 3; do
  for n in pingpong_same pingpong_diff pingpong_same_proxy pingpong_diff_proxy; do
    curl -s -X POST "$URL/run" -H "Content-Type: application/json" --data-binary "$(req interactive_pipe_s12_$n)" > "$OUT/s12_$n.$i.json"
    printf '  %s #%s: user %s itr %s\n' "$n" "$i" \
      "$(jq -c '.[0] | {status, time: (.time/1e6|floor), runTime: (.runTime/1e6|floor)}' "$OUT/s12_$n.$i.json")" \
      "$(jq -c '.[1] | {status, time: (.time/1e6|floor), runTime: (.runTime/1e6|floor), stderr: .files.stderr}' "$OUT/s12_$n.$i.json")" | tee -a "$OUT/s12_pingpong.txt"
  done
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

# 5. クリーンアップ: 作った fileId を消す（消せなくても続ける）
for f in $(curl -s "$URL/file" | jq -r 'keys[]? // empty'); do curl -s -X DELETE "$URL/file/$f" >/dev/null || true; done
echo done
