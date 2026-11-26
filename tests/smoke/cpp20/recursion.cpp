// 10^6 段の再帰（stackLimit が効いていること）。volatile で末尾再帰の最適化を防ぐ。
#include <cstdio>
long long f(int n) {
  volatile char pad[64];
  pad[0] = static_cast<char>(n);
  if (n == 0) return pad[0];
  return n + f(n - 1) + pad[0] - static_cast<char>(n);
}
int main() { std::printf("%lld\n", f(1000000)); }
