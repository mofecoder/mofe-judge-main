/* 10^6 段の再帰（stackLimit が効いていること）。volatile で末尾再帰の最適化を防ぐ。 */
#include <stdio.h>
long long f(int n) {
  volatile char pad[64];
  pad[0] = (char)n;
  if (n == 0) return pad[0];
  return n + f(n - 1) + pad[0] - (char)n;
}
int main(void) { printf("%lld\n", f(1000000)); return 0; }
