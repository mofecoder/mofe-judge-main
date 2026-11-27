// e2e 用の部分点の checker: 出力した整数（0〜100）をそのまま点にする。100 なら AC、それ以外は WA。
#include <cstdio>
#include "testlib.h"

int main(int argc, char* argv[]) {
    registerTestlibCmd(argc, argv);
    int score = ouf.readInt(0, 100, "score");
    std::printf("MofeJudge::Score(%d)\n", score);
    if (score == 100) quitf(_ok, "full score");
    quitf(_wa, "partial score %d", score);
}
