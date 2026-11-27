// 1.5 GiB を確保して触る（メモリ上限は 1,024,000 KB）。
// volatile で書く（malloc と memset だけだと、GCC が確保ごと消してしまう）。
#include <cstdio>
#include <cstdlib>
int main() {
    size_t n = (size_t)1536 << 20;
    volatile char* p = (volatile char*)std::malloc(n);
    if (!p) return 1;
    for (size_t i = 0; i < n; i += 4096) p[i] = 1;
    std::printf("%d\n", p[n - 1]);
}
