// インタラクティブ（S12）: 1 回質問して終了コード 1。interactor は EOF を読んで WA になり、提出の RE より WA が先。
#include <cstdio>
int main() {
    long long n;
    if (std::scanf("%lld", &n) != 1) return 0;
    std::printf("? 1\n");
    std::fflush(stdout);
    return 1;
}
