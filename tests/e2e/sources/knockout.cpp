// TLE ノックアウトの e2e: n * 2 を出す。02（n = 2）は TLE、03（n = 3）は WA。
#include <cstdio>

int main() {
    int n;
    if (std::scanf("%d", &n) != 1) return 1;
    if (n == 2) {
        volatile unsigned long long x = 0;
        for (;;) x++;
    }
    std::printf("%d\n", n == 3 ? 0 : n * 2);
}
