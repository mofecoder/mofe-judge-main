// デバッグ提出（S7b）: 少し書いてからビジーループ（TLE）。checker は動かないので user のストリームだけ。
#include <iostream>
int main() {
    std::cout << "partial answer" << std::endl;
    std::cerr << "entering loop" << std::endl;
    volatile unsigned long long x = 0;
    for (;;) x++;
}
