// S7: pipeMapping の確認用の interactor（testlib なし）。
// in.txt の秘密の数を、提出に「? x」で当てさせる。「! x」で答え合わせ。
// 正解なら stderr に "ok"、終了コード 0。外れ・EOF・質問が多すぎれば "wrong answer"、終了コード 1。
#include <cstdio>
#include <cstring>
int main(int argc, char** argv) {
    FILE* in = std::fopen(argc > 1 ? argv[1] : "in.txt", "r");
    int secret = 0;
    if (!in || std::fscanf(in, "%d", &secret) != 1) { std::fprintf(stderr, "FAIL no input\n"); return 3; }
    for (int q = 0; q < 30; q++) {
        char op[4]; int x;
        if (std::scanf("%3s %d", op, &x) != 2) { std::fprintf(stderr, "wrong answer unexpected EOF\n"); return 1; }
        if (std::strcmp(op, "!") == 0) {
            if (x == secret) { std::fprintf(stderr, "ok %d queries\n", q); return 0; }
            std::fprintf(stderr, "wrong answer %d != %d\n", x, secret); return 1;
        }
        std::printf("%s\n", x < secret ? "<" : x > secret ? ">" : "=");
        std::fflush(stdout);
    }
    std::fprintf(stderr, "wrong answer too many queries\n");
    return 1;
}
