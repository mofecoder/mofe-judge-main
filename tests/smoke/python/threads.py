# 4スレッドが1コアでも正しく終わること。
import threading

done = []
lock = threading.Lock()


def work():
    s = 0
    for j in range(10**6):
        s += j
    with lock:
        done.append(s)


ts = [threading.Thread(target=work) for _ in range(4)]
for t in ts:
    t.start()
for t in ts:
    t.join()
print(len(done), "ok")
