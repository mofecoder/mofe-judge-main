// デバッグ提出（S7b）: stderr に 2 MiB 書いてから正しく答える（AC）。
// user_stderr は保存の上限（1 MiB）で途中まで。
#include <iostream>
#include <string>
int main() {
    long long a, b;
    std::cin >> a >> b;
    std::string line(1023, 'x');
    for (int i = 0; i < 2048; i++) std::cerr << line << '\n';
    std::cout << a + b << std::endl;
}
