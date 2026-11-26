// 4スレッドが1コアでも正しく終わること（procLimit と cpuSetLimit）。
#include <atomic>
#include <cstdio>
#include <thread>
#include <vector>
int main() {
  std::atomic<int> done{0};
  std::vector<std::thread> ts;
  for (int i = 0; i < 4; i++)
    ts.emplace_back([&] {
      volatile long long s = 0;
      for (int j = 0; j < 10000000; j++) s += j;
      done++;
    });
  for (auto& t : ts) t.join();
  std::printf("%d ok\n", done.load());
}
