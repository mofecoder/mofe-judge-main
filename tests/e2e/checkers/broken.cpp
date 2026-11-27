// e2e 用（S7c）: コンパイルできない checker。この問題の提出は IE になり、Discord に通知が届く。
#include "testlib.h"

int main(int argc, char* argv[]) {
    registerTestlibCmd(argc, argv);
    this_does_not_compile;
}
