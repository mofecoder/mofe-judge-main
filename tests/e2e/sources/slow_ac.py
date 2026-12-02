# ジャッジ中のリジャッジ用: ケースごとに 0.6 秒待ってから答える（TL 1000 ms の内側）。
import time
a, b = map(int, input().split())
time.sleep(0.6)
print(a + b)
