// libc++ 用の bits/stdc++.h（/opt/clang/include）と AC Library が使えること。
#include <bits/stdc++.h>
#include <atcoder/dsu>
int main() {
  atcoder::dsu d(2);
  d.merge(0, 1);
  if (d.same(0, 1)) std::puts("Hello, World!");
}
