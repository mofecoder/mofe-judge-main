#include <cstdio>
#include <cstdlib>
#include <cstring>
// argv[1] MB を確保して全ページに触る
int main(int argc, char** argv) {
  long mb = atol(argv[1]);
  char* p = (char*)malloc(mb << 20);
  if (!p) { puts("malloc failed"); return 1; }
  memset(p, 1, mb << 20);
  long s = 0; for (long i = 0; i < (mb << 20); i += 4096) s += p[i];
  printf("%ld\n", s);
}
