# 10^6 段の再帰（メインのスタックは stackLimit に従う）。
def f(n : Int64) : Int64
  n == 0 ? 0_i64 : n + f(n - 1)
end

puts f(ARGV.size.to_i64 + 1_000_000)
