# インタラクティブ（S12）の AC（Python）: print の flush=True を忘れない。
n = int(input())
lo, hi = 1, n
while True:
    mid = (lo + hi) // 2
    print(f"? {mid}", flush=True)
    r = input().strip()
    if r == "=":
        print(f"! {mid}", flush=True)
        break
    if r == ">":
        lo = mid + 1
    else:
        hi = mid - 1
