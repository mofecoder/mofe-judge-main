// e2e 用の interactor（S12）: in.txt の「n 秘密の数」を、提出に「? x」で当てさせる。
// 応答は 秘密 < x なら「<」、秘密 > x なら「>」、同じなら「=」。「! x」で答える。質問は 30 回まで。
// 31 回目の質問で tout に MofeJudge::Status(QLE) を書いて WA。正解なら tout に質問の回数を書く。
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
            tout << "queries " << q << std::endl;
            quitf(_ok, "%d queries", q);
        }
        if (++q > 30) {
            tout << "MofeJudge::Status(QLE)" << std::endl;
            quitf(_wa, "too many queries");
        }
        std::cout << (secret < x ? "<" : secret > x ? ">" : "=") << std::endl;
    }
}
