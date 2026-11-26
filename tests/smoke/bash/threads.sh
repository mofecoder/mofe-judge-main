# Bash にスレッドは無いので、4つのサブシェルをバックグラウンドで並行に動かす。
work() {
  local s=0 j
  for ((j = 0; j < 100000; j++)); do s=$((s + j)); done
  ((s > 0))
}
pids=()
for i in 1 2 3 4; do work & pids+=($!); done
done=0
for p in "${pids[@]}"; do wait "$p" && done=$((done + 1)); done
echo "$done ok"
