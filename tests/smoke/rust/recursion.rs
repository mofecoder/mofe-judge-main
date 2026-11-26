// 10^6 段の再帰（stackLimit が効いていること）。black_box でループへの最適化を防ぐ。
use std::hint::black_box;

fn f(n: u64) -> u64 {
    if n == 0 { 0 } else { black_box(n) + f(n - 1) }
}

fn main() {
    println!("{}", f(black_box(1_000_000)));
}
