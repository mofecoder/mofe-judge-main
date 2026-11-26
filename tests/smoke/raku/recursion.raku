# 10^5 段の再帰（MoarVM のフレームはヒープにある）。
# Raku は再帰が遅く、10^6 段は smoke の TL（2 秒）に収まらないので 10^5 段にする（decisions.md）。
sub f(Int $n --> Int) { $n == 0 ?? 0 !! $n + f($n - 1) }
say f(100_000);
