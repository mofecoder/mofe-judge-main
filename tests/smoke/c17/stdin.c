#include <stdio.h>
int main(void) {
  long long a, b;
  char s[64];
  if (scanf("%lld %lld %63s", &a, &b, s) != 3) return 1;
  printf("%lld\n%s\n", a + b, s);
  return 0;
}
