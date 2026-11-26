# 4スレッドが1コアでも正しく終わること（procLimit と cpuSetLimit）。
import std/[typedthreads, atomics]

var done: Atomic[int]

proc work() {.thread.} =
  var s {.volatile.} = 0
  for j in 0 ..< 10_000_000:
    s = s + j
  if s > 0:
    done.atomicInc

var ts: array[4, Thread[void]]
for t in ts.mitems:
  createThread(t, work)
joinThreads(ts)
echo done.load, " ok"
