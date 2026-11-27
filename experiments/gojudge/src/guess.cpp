// S7: pipeMapping の確認用の提出。1..1000 を二分探索する。
// 引数 "busy" なら何も読まずにビジーループ（TLE）、"exit" なら1問目で RE（終了コード 1）。
#include <cstdio>
#include <cstring>
int main(int argc, char** argv) {
    const char* mode = argc > 1 ? argv[1] : "";
    if (std::strcmp(mode, "busy") == 0) { volatile unsigned long x = 0; for (;;) x++; }
    int lo = 1, hi = 1000;
    while (lo < hi) {
        int mid = (lo + hi) / 2;
        std::printf("? %d\n", mid); std::fflush(stdout);
        if (std::strcmp(mode, "exit") == 0) return 1;
        char r[4];
        if (std::scanf("%3s", r) != 1) return 2;
        if (r[0] == '=') { lo = hi = mid; break; }
        if (r[0] == '<') lo = mid + 1; else hi = mid - 1;
    }
    std::printf("! %d\n", lo); std::fflush(stdout);
    return 0;
}
