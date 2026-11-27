// e2e 用の checker（testlib の wcmp 相当）: 空白で区切った単語を順に比べる。
#include <string>
#include "testlib.h"

int main(int argc, char* argv[]) {
    registerTestlibCmd(argc, argv);
    int n = 0;
    while (!ans.seekEof()) {
        std::string expected = ans.readWord();
        n++;
        if (ouf.seekEof()) quitf(_wa, "word %d is missing", n);
        std::string got = ouf.readWord();
        if (expected != got) quitf(_wa, "word %d differs: expected '%s', found '%s'", n, expected.c_str(), got.c_str());
    }
    if (!ouf.seekEof()) quitf(_wa, "extra output");
    quitf(_ok, "%d words", n);
}
