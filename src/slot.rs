//! CPU コアの貸し出し（詳細設計 ②-6）。judge-engine の `CorePool` を流用。
//!
//! slot 1つにつきコアを1つ使う。コンパイルに複数のコアを使う言語（`compile_cores`）は、
//! 空いているコアがあれば待たずに借りる（[`CorePool::try_acquire`]）。

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use tokio::sync::Notify;

pub struct CorePool {
    available: Mutex<VecDeque<u32>>,
    notify: Notify,
}

impl CorePool {
    pub fn new(cores: impl IntoIterator<Item = u32>) -> Arc<Self> {
        Arc::new(Self {
            available: Mutex::new(cores.into_iter().collect()),
            notify: Notify::new(),
        })
    }

    /// 空くまで待つ。
    pub async fn acquire(self: &Arc<Self>) -> CoreLease {
        loop {
            if let Some(lease) = self.try_acquire() {
                return lease;
            }
            self.notify.notified().await;
        }
    }

    /// 空いていれば借りる。
    pub fn try_acquire(self: &Arc<Self>) -> Option<CoreLease> {
        let core = self.available.lock().expect("cores").pop_front()?;
        Some(CoreLease {
            core,
            pool: Arc::clone(self),
        })
    }

    /// 空いているコアの数。
    pub fn available(&self) -> usize {
        self.available.lock().expect("cores").len()
    }

    fn release(&self, core: u32) {
        self.available.lock().expect("cores").push_back(core);
        self.notify.notify_one();
    }
}

/// 借りたコア。drop で返す。
pub struct CoreLease {
    core: u32,
    pool: Arc<CorePool>,
}

impl CoreLease {
    pub fn core(&self) -> u32 {
        self.core
    }
}

impl Drop for CoreLease {
    fn drop(&mut self) {
        self.pool.release(self.core);
    }
}

/// cpuSetLimit の文字列（例: `3`、`3,5`）。
pub fn cpu_set(cores: &[u32]) -> String {
    cores
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// cpuset の list 形式（`0-3,8`）を読む。
pub fn parse_cpu_list(s: &str) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    for part in s.trim().split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b): (u32, u32) = (a.parse().ok()?, b.parse().ok()?);
                if a > b {
                    return None;
                }
                out.extend(a..=b);
            }
            None => out.push(part.parse().ok()?),
        }
    }
    Some(out)
}

/// 物理コアごとに1つ（兄弟のうち番号の小さいもの）を選び、コア 0 と同じ物理コアは除く。
/// `siblings` は「論理 CPU → その thread_siblings_list」。
pub fn choose_slots(siblings: &BTreeMap<u32, Vec<u32>>) -> Vec<u32> {
    let mut chosen: Vec<u32> = Vec::new();
    let mut seen: Vec<Vec<u32>> = Vec::new();
    for (&cpu, sib) in siblings {
        let mut group = sib.clone();
        if !group.contains(&cpu) {
            group.push(cpu);
        }
        group.sort_unstable();
        group.dedup();
        if group.contains(&0) || seen.contains(&group) {
            continue;
        }
        chosen.push(group[0]);
        seen.push(group);
    }
    chosen.sort_unstable();
    chosen
}

/// `/sys/devices/system/cpu` から slot に使うコアを選ぶ。
pub fn detect_slots(sys_cpu_dir: &Path) -> io::Result<Vec<u32>> {
    let mut siblings = BTreeMap::new();
    for entry in std::fs::read_dir(sys_cpu_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(cpu) = name
            .to_str()
            .and_then(|n| n.strip_prefix("cpu"))
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let path = entry.path().join("topology/thread_siblings_list");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue; // オフラインの CPU には topology が無い
        };
        let list = parse_cpu_list(&text).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {text:?}", path.display()),
            )
        })?;
        siblings.insert(cpu, list);
    }
    Ok(choose_slots(&siblings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_list() {
        assert_eq!(parse_cpu_list("0-3,8\n"), Some(vec![0, 1, 2, 3, 8]));
        assert_eq!(parse_cpu_list("5"), Some(vec![5]));
        assert_eq!(parse_cpu_list("0,4"), Some(vec![0, 4]));
        assert_eq!(parse_cpu_list("3-1"), None);
        assert_eq!(parse_cpu_list("x"), None);
    }

    fn sib(pairs: &[(u32, &str)]) -> BTreeMap<u32, Vec<u32>> {
        pairs
            .iter()
            .map(|&(c, s)| (c, parse_cpu_list(s).unwrap()))
            .collect()
    }

    /// SMT あり（Linux の典型: cpu N と N+4 が兄弟）。コア 0 の兄弟 4 も除く。
    #[test]
    fn smt_interleaved() {
        let s = sib(&[
            (0, "0,4"),
            (1, "1,5"),
            (2, "2,6"),
            (3, "3,7"),
            (4, "0,4"),
            (5, "1,5"),
            (6, "2,6"),
            (7, "3,7"),
        ]);
        assert_eq!(choose_slots(&s), vec![1, 2, 3]);
    }

    /// SMT あり（隣り合う番号が兄弟）。
    #[test]
    fn smt_adjacent() {
        let s = sib(&[(0, "0-1"), (1, "0-1"), (2, "2-3"), (3, "2-3")]);
        assert_eq!(choose_slots(&s), vec![2]);
    }

    /// SMT なし。
    #[test]
    fn no_smt() {
        let s = sib(&[(0, "0"), (1, "1"), (2, "2"), (3, "3")]);
        assert_eq!(choose_slots(&s), vec![1, 2, 3]);
        assert_eq!(choose_slots(&sib(&[(0, "0")])), Vec::<u32>::new());
    }

    #[test]
    fn detect_from_sysfs() {
        let tmp = tempfile::tempdir().unwrap();
        for (cpu, list) in [(0, "0,2"), (1, "1,3"), (2, "0,2"), (3, "1,3")] {
            let d = tmp.path().join(format!("cpu{cpu}/topology"));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("thread_siblings_list"), format!("{list}\n")).unwrap();
        }
        std::fs::create_dir_all(tmp.path().join("cpufreq")).unwrap();
        std::fs::create_dir_all(tmp.path().join("cpu9")).unwrap(); // オフライン
        assert_eq!(detect_slots(tmp.path()).unwrap(), vec![1]);
    }

    #[test]
    fn cpu_set_string() {
        assert_eq!(cpu_set(&[3]), "3");
        assert_eq!(cpu_set(&[3, 5]), "3,5");
    }

    #[tokio::test]
    async fn pool_lends_and_returns() {
        let pool = CorePool::new([1, 2]);
        let a = pool.acquire().await;
        let b = pool.try_acquire().unwrap();
        assert_eq!((a.core(), b.core()), (1, 2));
        assert!(pool.try_acquire().is_none());
        let p = Arc::clone(&pool);
        let waiter = tokio::spawn(async move { p.acquire().await.core() });
        tokio::task::yield_now().await;
        drop(a);
        assert_eq!(waiter.await.unwrap(), 1);
        assert_eq!(pool.available(), 1);
        drop(b);
        assert_eq!(pool.available(), 2);
    }
}
