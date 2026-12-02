// e2e 用の部分点の interactor（S12）: guess.cpp と同じやり取りで、質問は n 回まで。
// 正解のとき、質問が 12 回以下なら MofeJudge::Score(100) で AC、それより多ければ MofeJudge::Score(40) で WA。
#include <iostream>
#include "testlib.h"

int main(int argc, char* argv[]) {
    registerInteraction(argc, argv);
    long long n = inf.readLong();
    long long secret = inf.readLong();
    std::cout << n << std::endl;
    int q = 0;
    while (true) {
        std::string op = ouf.readToken("[?!]", "op");
        long long x = ouf.readLong(1, n, "x");
        if (op == "!") {
            if (x != secret) quitf(_wa, "expected %lld, found %lld", secret, x);
            int score = q <= 12 ? 100 : 40;
            tout << "MofeJudge::Score(" << score << ")" << std::endl;
            if (score == 100) quitf(_ok, "%d queries", q);
            quitf(_wa, "%d queries is too many for full score", q);
        }
        if (++q > n) {
            tout << "MofeJudge::Status(QLE)" << std::endl;
            quitf(_wa, "too many queries");
        }
        std::cout << (secret < x ? "<" : secret > x ? ">" : "=") << std::endl;
    }
}
