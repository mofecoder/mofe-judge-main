// S12: インタラクティブの提出。1 番目の引数で動きを変える。
//   （なし）  1..1000 を二分探索する
//   busy      何も読まずにビジーループ
//   noflush   「? 500」を flush せずに答えを待つ（両方が相手を待つ）
//   flood     読まずに書き続ける
//   exit      何も読まずに終了コード 1
//   pingpong  n を読み、n 回「x を送って x+1 を読む」。最後に「! n」
#include <cstdio>
#include <cstring>
int main(int argc, char** argv) {
    const char* mode = argc > 1 ? argv[1] : "";
    if (std::strcmp(mode, "busy") == 0) { volatile unsigned long x = 0; for (;;) x++; }
    if (std::strcmp(mode, "exit") == 0) return 1;
    if (std::strcmp(mode, "flood") == 0) { for (;;) { std::fputs("? 1\n", stdout); } }
    if (std::strcmp(mode, "noflush") == 0) {
        std::printf("? 500\n");
        char r[4];
        if (std::scanf("%3s", r) != 1) return 2;
        return 0;
    }
    if (std::strcmp(mode, "pingpong") == 0) {
        int n;
        if (std::scanf("%d", &n) != 1) return 2;
        int x = 0;
        for (int i = 0; i < n; i++) {
            std::printf("%d\n", x); std::fflush(stdout);
            int y;
            if (std::scanf("%d", &y) != 1) return 2;
            x = y;
        }
        std::printf("! %d\n", n); std::fflush(stdout);
        return 0;
    }
    int lo = 1, hi = 1000;
    while (lo < hi) {
        int mid = (lo + hi) / 2;
        std::printf("? %d\n", mid); std::fflush(stdout);
        char r[4];
        if (std::scanf("%3s", r) != 1) return 2;
        if (r[0] == '=') { lo = hi = mid; break; }
        if (r[0] == '<') lo = mid + 1; else hi = mid - 1;
    }
    std::printf("! %d\n", lo); std::fflush(stdout);
    return 0;
}
