// インタラクティブ（S12）の WA: 二分探索で見つけた数より 1 大きい数を答える。
#include <cstdio>
int main() {
    long long n;
    if (std::scanf("%lld", &n) != 1) return 0;
    long long lo = 1, hi = n;
    int q = 0;
    while (true) {
        long long mid = (lo + hi) / 2;
        std::printf("? %lld\n", mid);
        std::fflush(stdout);
        q++;
        char r[4];
        if (std::scanf("%3s", r) != 1) return 0;
        if (r[0] == '=') {
            std::printf("! %lld\n", mid == n ? 1 : mid + 1);
            std::fflush(stdout);
            break;
        }
        if (r[0] == '>') lo = mid + 1; else hi = mid - 1;
    }
    std::fprintf(stderr, "queries=%d\n", q);
}
