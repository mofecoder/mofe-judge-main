# 10^6 段の再帰（stackLimit が効いていること）。volatile でループへの最適化を防ぐ。
proc f(n: int): int =
  var pad {.volatile.} = n
  if n == 0: 0 else: pad + f(n - 1)

echo f(1_000_000)
