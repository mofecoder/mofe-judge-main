// インタラクティブ（S12）の TLE: 質問を flush せずに応答を待つ（提出と interactor の両方が相手を待つ）。
#include <cstdio>
int main() {
    long long n;
    if (std::scanf("%lld", &n) != 1) return 0;
    std::printf("? 1\n");
    char r[4];
    if (std::scanf("%3s", r) != 1) return 0;
}
