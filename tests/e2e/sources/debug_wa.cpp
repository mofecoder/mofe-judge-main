// デバッグ提出（S7b）: stderr にデバッグ出力を書き、差を答える（WA）。4 ストリームすべてが保存される。
#include <iostream>
int main() {
    long long a, b;
    std::cin >> a >> b;
    std::cerr << "debug: a=" << a << " b=" << b << std::endl;
    std::cout << a - b << std::endl;
}
