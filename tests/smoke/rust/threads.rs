// 4スレッドが1コアでも正しく終わること（procLimit と cpuSetLimit）。
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};

fn main() {
    let done = AtomicUsize::new(0);
    std::thread::scope(|sc| {
        for _ in 0..4 {
            sc.spawn(|| {
                let mut s = 0u64;
                for j in 0..10_000_000u64 {
                    s = black_box(s + j);
                }
                if s > 0 {
                    done.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
    });
    println!("{} ok", done.load(Ordering::SeqCst));
}
