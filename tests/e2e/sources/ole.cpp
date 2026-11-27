// 70 MiB を出力する（上限は 64 MiB）。
#include <cstdio>
#include <vector>
int main() {
    std::vector<char> buf(1 << 20, 'a');
    for (int i = 0; i < 70; i++) std::fwrite(buf.data(), 1, buf.size(), stdout);
}
