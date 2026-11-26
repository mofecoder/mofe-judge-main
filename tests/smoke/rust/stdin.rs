// 外部 crate（proconio）が使えることも確かめる。
use proconio::input;

fn main() {
    input! { a: i64, b: i64, s: String }
    println!("{}", a + b);
    println!("{s}");
}
