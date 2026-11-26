#include <cstdio>
// 10^6 段の再帰。最適化で消されないように volatile を使う
volatile int sink;
__attribute__((noinline, optimize("O0"))) int f(int n) { char buf[64]; buf[n % 64] = (char)n; sink = buf[(n * 7) % 64]; return n == 0 ? 0 : f(n - 1) + 1; }
int main() { printf("%d\n", f(1000000)); }
