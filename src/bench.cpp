// 起動時ベンチマーク（judge_workers.bench_ms）。入力なし、結果は固定。
// 0.1〜0.5 秒ほどの、メモリとループの両方を使う計算。中身を変えると bench_ms の比較ができなくなる。
#include <cstdint>
#include <cstdio>
#include <vector>

int main() {
    const int n = 20000000;
    std::vector<bool> composite(n + 1);
    int primes = 0;
    for (int i = 2; i <= n; i++) {
        if (composite[i]) continue;
        primes++;
        for (long long j = (long long)i * i; j <= n; j += i) composite[j] = true;
    }
    uint64_t x = 88172645463325252ULL, acc = 0;
    for (int i = 0; i < 100000000; i++) {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        acc += x;
    }
    std::printf("%d %llu\n", primes, (unsigned long long)acc);
    return 0;
}
