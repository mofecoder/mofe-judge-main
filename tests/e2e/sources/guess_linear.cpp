// インタラクティブ（S12）: 1 から順に聞く。guess では 31 回目の質問で QLE、guess_partial では質問が多くて 40 点。
#include <cstdio>
int main() {
    long long n;
    if (std::scanf("%lld", &n) != 1) return 0;
    for (long long x = 1; x <= n; x++) {
        std::printf("? %lld\n", x);
        std::fflush(stdout);
        char r[4];
        if (std::scanf("%3s", r) != 1) return 0;
        if (r[0] == '=') {
            std::printf("! %lld\n", x);
            std::fflush(stdout);
            return 0;
        }
    }
}
