# 5×10^5 段の再帰（stackLimit が効いていること）。
# PyPy は1段に約 1.1 KB 使い、10^6 段ではデフォルトのメモリ上限（1,024,000 KB）を超えるので、段数を半分にする（decisions.md）。
import sys

sys.setrecursionlimit(5 * 10**5 + 100)


def f(n):
    if n == 0:
        return 0
    return n + f(n - 1)


print(f(5 * 10**5))
