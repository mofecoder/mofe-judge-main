#include <chrono>
#include <cstdio>
// 約1秒のビジーループ（wall 時計で止める）
int main() {
  auto st = std::chrono::steady_clock::now();
  volatile unsigned long x = 0;
  while (std::chrono::steady_clock::now() - st < std::chrono::seconds(1)) x++;
  printf("%lu\n", (unsigned long)x > 0);
}
