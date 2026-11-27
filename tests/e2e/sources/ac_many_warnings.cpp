// -Wall -Wextra の警告（unused variable）を 64 KiB より多く出すが、コンパイルは成功する。
#include <iostream>
#define W(n) inline int f##n(int a) { int unused_##n; return a; }
#define W10(n) W(n##0) W(n##1) W(n##2) W(n##3) W(n##4) W(n##5) W(n##6) W(n##7) W(n##8) W(n##9)
#define W100(n) W10(n##0) W10(n##1) W10(n##2) W10(n##3) W10(n##4) W10(n##5) W10(n##6) W10(n##7) W10(n##8) W10(n##9)
W100(1) W100(2) W100(3) W100(4) W100(5)
int main() {
    long long a, b;
    std::cin >> a >> b;
    std::cout << a + b << std::endl;
}
