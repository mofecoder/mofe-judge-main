// e2e 用の壊れた interactor: いつも _fail（終了コード 3）で終わる。提出は IE になり、通知が届く。
#include "testlib.h"

int main(int argc, char* argv[]) {
    registerInteraction(argc, argv);
    quitf(_fail, "broken interactor");
}
