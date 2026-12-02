// インタラクティブ: 本番と同じ `./interactor in.txt out.txt ans.txt` の形の interactor（testlib なし）。5 番目の引数で動きを変える。
//   （なし）  in.txt の秘密の数を「? x」で当てさせる。正解なら tout（out.txt）に MofeJudge::Score(質問の回数)、stderr に ok
//   big       tout に 100 KiB 書いてから（なし）と同じ
//   notout    tout を作らずに（なし）と同じ
//   early     何も読まずに tout に MofeJudge::Status(QLE)、stderr に wrong answer を書いて終了コード 1
//   spam      読まずに stdout に 1 MiB 書いてから（なし）と同じ（提出が先に終わると SIGPIPE になるか）
//   pingpong  in.txt の n を送り、n 回「x を読んで x+1 を返す」。最後に「! n」を読めば ok
#include <cstdio>
#include <cstring>
int main(int argc, char** argv) {
    const char* mode = argc > 4 ? argv[4] : "";
    FILE* in = std::fopen(argv[1], "r");
    int secret = 0;
    if (!in || std::fscanf(in, "%d", &secret) != 1) { std::fprintf(stderr, "FAIL no input\n"); return 3; }
    FILE* tout = nullptr;
    if (std::strcmp(mode, "notout") != 0) tout = std::fopen(argv[2], "w");
    if (std::strcmp(mode, "big") == 0) for (int i = 0; i < 100 * 1024 / 16; i++) std::fputs("0123456789abcde\n", tout);
    if (std::strcmp(mode, "spam") == 0) {
        for (int i = 0; i < 1024 * 1024 / 16; i++) std::fputs("0123456789abcde\n", stdout);
        std::fflush(stdout);
    }
    if (std::strcmp(mode, "early") == 0) {
        std::fputs("MofeJudge::Status(QLE)\n", tout);
        std::fprintf(stderr, "wrong answer early exit\n");
        return 1;
    }
    if (std::strcmp(mode, "pingpong") == 0) {
        std::printf("%d\n", secret); std::fflush(stdout);
        for (int i = 0; i < secret; i++) {
            int x;
            if (std::scanf("%d", &x) != 1) { std::fprintf(stderr, "wrong answer EOF at %d\n", i); return 1; }
            std::printf("%d\n", x + 1); std::fflush(stdout);
        }
        char op[4]; int x;
        if (std::scanf("%3s %d", op, &x) != 2 || x != secret) { std::fprintf(stderr, "wrong answer final\n"); return 1; }
        std::fprintf(stderr, "ok %d round trips\n", secret);
        return 0;
    }
    for (int q = 0; q < 30; q++) {
        char op[4]; int x;
        if (std::scanf("%3s %d", op, &x) != 2) { std::fprintf(stderr, "wrong answer unexpected EOF\n"); return 1; }
        if (std::strcmp(op, "!") == 0) {
            if (x == secret) {
                if (tout) std::fprintf(tout, "MofeJudge::Score(%d)\n", 100 - q);
                std::fprintf(stderr, "ok %d queries\n", q);
                return 0;
            }
            std::fprintf(stderr, "wrong answer %d != %d\n", x, secret); return 1;
        }
        std::printf("%s\n", x < secret ? "<" : x > secret ? ">" : "=");
        std::fflush(stdout);
    }
    if (tout) std::fputs("MofeJudge::Status(QLE)\n", tout);
    std::fprintf(stderr, "wrong answer too many queries\n");
    return 1;
}
