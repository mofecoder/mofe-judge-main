// インタラクティブ（S12）の RE: 正しく答えてから終了コード 1（interactor は ok なので RE）。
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
            std::printf("! %lld\n", mid);
            std::fflush(stdout);
            break;
        }
        if (r[0] == '>') lo = mid + 1; else hi = mid - 1;
    }
    std::fprintf(stderr, "queries=%d\n", q);
    return 1;
}
