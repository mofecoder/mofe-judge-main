// コンパイルに時間がかかる（constexpr の評価）が、通れば A+B を出す。e2e の stop の段で使う。
// constexpr の評価は 1 回あたりの演算数に上限があるので、引数の違う評価を PARTS 回させる。
#include <iostream>
#include <utility>
#ifndef PARTS
#define PARTS 24  // Mac（dev-sandbox）で約 20 秒。コンパイルの上限（30 秒）を超えたら CE になるだけ
#endif
constexpr long long heavy(long long k) {
    long long s = 0;
    for (long long i = 0; i < 4; i++)
        for (long long j = 0; j < 200000; j++) s += (i ^ j ^ k) & 7;
    return s;
}
template <int K>
constexpr long long V = heavy(K);
template <int... K>
constexpr long long sum(std::integer_sequence<int, K...>) {
    return (0 + ... + V<K>);
}
constexpr long long H = sum(std::make_integer_sequence<int, PARTS>{});
int main() {
    long long a, b;
    std::cin >> a >> b;
    std::cout << a + b + (H < 0 ? 1 : 0) << "\n";
}
