// 標準エラー出力に 1 MiB を書いてから正しく答える（stderr は結果の判定に使わない）。
#include <iostream>
#include <string>
int main() {
    long long a, b;
    std::cin >> a >> b;
    std::string line(1023, 'x');
    for (int i = 0; i < 1024; i++) std::cerr << line << '\n';
    std::cout << a + b << std::endl;
}
