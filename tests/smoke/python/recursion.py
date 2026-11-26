# 10^6 段の再帰（stackLimit が効いていること）。threading.stack_size は使わない。
import sys

sys.setrecursionlimit(10**6 + 100)


def f(n):
    if n == 0:
        return 0
    return n + f(n - 1)


print(f(10**6))
