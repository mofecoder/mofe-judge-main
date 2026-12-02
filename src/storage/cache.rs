//! 手元のファイルキャッシュ。
//!
//! - `tc/<uuid>/<name>.<generation>.in|out`（テストケース）
//! - `checker/<sha256>`（checker と interactor の実行ファイル）
//!
//! 書き込みは同じディレクトリの一時ファイルに書いてから rename する。使ったら mtime を
//! 更新し、[`Cache::evict`] で mtime の古い順に消す（LRU）。テストケースの古い generation も
//! [`Cache::evict`] で消す（ジャッジが無いときに呼ぶ）。

use std::collections::HashMap;
use std::fs::{self, File, FileTimes};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

const TMP_PREFIX: &str = ".tmp-";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Input,
    Output,
}

impl Kind {
    pub fn ext(self) -> &'static str {
        match self {
            Kind::Input => "in",
            Kind::Output => "out",
        }
    }
    /// GCS のディレクトリ名。
    pub fn gcs_dir(self) -> &'static str {
        match self {
            Kind::Input => "input",
            Kind::Output => "output",
        }
    }
}

/// 手元のファイルキャッシュ。worker から見た場所（`dir`）と go-judge から見た場所（`sandbox_dir`）を持つ。
pub struct Cache {
    dir: PathBuf,
    sandbox_dir: PathBuf,
    locks: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
}

/// パスの1要素として安全か（`/` や `..` を含まない）。
pub(crate) fn is_safe_component(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.contains(['/', '\\', '\0'])
        && !s.starts_with(TMP_PREFIX)
}

impl Cache {
    pub fn new(dir: impl Into<PathBuf>, sandbox_dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            sandbox_dir: sandbox_dir.into(),
            locks: Mutex::new(HashMap::new()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn testcase_dir(&self, uuid: &str) -> PathBuf {
        self.dir.join("tc").join(uuid)
    }

    pub fn testcase_path(&self, uuid: &str, name: &str, generation: i64, kind: Kind) -> PathBuf {
        self.testcase_dir(uuid)
            .join(format!("{name}.{generation}.{}", kind.ext()))
    }

    pub fn checker_path(&self, key: &str) -> PathBuf {
        self.dir.join("checker").join(key)
    }

    /// worker から見たパスを go-judge から見たパスに直す。
    pub fn to_sandbox(&self, path: &Path) -> PathBuf {
        match path.strip_prefix(&self.dir) {
            Ok(rel) => self.sandbox_dir.join(rel),
            Err(_) => path.to_path_buf(),
        }
    }

    /// 同じ問題を2つの slot が同時に準備しないためのロック（uuid ごと）。
    pub async fn lock_problem(&self, uuid: &str) -> OwnedMutexGuard<()> {
        let m = self
            .locks
            .lock()
            .expect("locks")
            .entry(uuid.to_string())
            .or_default()
            .clone();
        m.lock_owned().await
    }

    /// 一時ファイルに書いて rename する。
    pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
        let dir = path.parent().expect("親ディレクトリ");
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{TMP_PREFIX}{}", ulid::Ulid::generate()));
        let result = (|| {
            let mut f = File::create(&tmp)?;
            f.write_all(data)?;
            f.sync_all()?;
            fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }

    /// あれば mtime を今にして true。
    pub fn touch(path: &Path) -> io::Result<bool> {
        match File::options().write(true).open(path) {
            Ok(f) => {
                f.set_times(FileTimes::new().set_modified(SystemTime::now()))?;
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// テストケースの古い generation を消し、合計が `max_bytes` を超えていれば mtime の古い順に
    /// 消す。消したバイト数を返す。ジャッジ中のファイルを消さないよう、ジャッジが無いときに呼ぶ。
    pub fn evict(&self, max_bytes: u64) -> io::Result<u64> {
        let mut removed = self.remove_stale_generations()?;
        let mut files = Vec::new();
        collect_files(&self.dir, &mut files)?;
        let mut total: u64 = files.iter().map(|(_, _, len)| len).sum();
        if total <= max_bytes {
            return Ok(removed);
        }
        files.sort_by_key(|(_, mtime, _)| *mtime);
        for (path, _, len) in files {
            if total <= max_bytes {
                break;
            }
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            total -= len;
            removed += len;
        }
        Ok(removed)
    }
}

/// テストケースのファイルの1つの generation: (generation, パス, バイト数)。`(name, ext)` ごとに集める。
type Version = (i64, PathBuf, u64);

impl Cache {
    /// `tc/<uuid>/<name>.<generation>.<ext>` のうち、同じ `<name>.<ext>` でいちばん大きい
    /// generation 以外を消す（GCS の generation は上書きのたびに大きくなる）。
    fn remove_stale_generations(&self) -> io::Result<u64> {
        let root = self.dir.join("tc");
        let dirs = match fs::read_dir(&root) {
            Ok(d) => d,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut removed = 0;
        for dir in dirs {
            let dir = dir?;
            if !dir.file_type()?.is_dir() {
                continue;
            }
            let mut files: HashMap<(String, String), Vec<Version>> = HashMap::new();
            for entry in fs::read_dir(dir.path())? {
                let entry = entry?;
                let file = entry.file_name();
                let Some(file) = file.to_str() else { continue };
                if file.starts_with(TMP_PREFIX) {
                    continue;
                }
                let Some((stem, ext)) = file.rsplit_once('.') else {
                    continue;
                };
                let Some((name, g)) = stem.rsplit_once('.') else {
                    continue;
                };
                let Ok(g) = g.parse::<i64>() else { continue };
                let len = entry.metadata()?.len();
                files
                    .entry((name.to_string(), ext.to_string()))
                    .or_default()
                    .push((g, entry.path(), len));
            }
            for (_, mut versions) in files {
                versions.sort_by_key(|(g, _, _)| *g);
                versions.pop(); // いちばん新しいものは残す
                for (_, path, len) in versions {
                    match fs::remove_file(&path) {
                        Ok(()) => removed += len,
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        Ok(removed)
    }
}

fn collect_files(dir: &Path, out: &mut Vec<(PathBuf, SystemTime, u64)>) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_dir() {
            collect_files(&entry.path(), out)?;
        } else if !entry.file_name().to_string_lossy().starts_with(TMP_PREFIX) {
            out.push((entry.path(), meta.modified()?, meta.len()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn set_mtime(path: &Path, secs_ago: u64) {
        let t = SystemTime::now() - Duration::from_secs(secs_ago);
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(t))
            .unwrap();
    }

    #[test]
    fn evict_removes_oldest_until_under_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = Cache::new(tmp.path(), "/cache");
        let a = cache.testcase_path("u1", "a", 1, Kind::Input);
        let b = cache.testcase_path("u1", "b", 1, Kind::Input);
        let c = cache.checker_path("k");
        for p in [&a, &b, &c] {
            Cache::write_atomic(p, &[0u8; 100]).unwrap();
        }
        set_mtime(&a, 300);
        set_mtime(&b, 100);
        set_mtime(&c, 200);

        assert_eq!(cache.evict(300).unwrap(), 0);
        assert_eq!(cache.evict(250).unwrap(), 100);
        assert!(!a.exists() && b.exists() && c.exists());

        // touch すると新しい扱いになる。
        assert!(Cache::touch(&c).unwrap());
        assert_eq!(cache.evict(100).unwrap(), 100);
        assert!(!b.exists() && c.exists());
        assert!(!Cache::touch(&b).unwrap());
    }

    #[test]
    fn evict_removes_stale_generations() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = Cache::new(tmp.path(), "/cache");
        let old_in = cache.testcase_path("u1", "01.txt", 5, Kind::Input);
        let new_in = cache.testcase_path("u1", "01.txt", 12, Kind::Input);
        let out = cache.testcase_path("u1", "01.txt", 5, Kind::Output);
        let other = cache.testcase_path("u2", "01.txt", 3, Kind::Input);
        for p in [&old_in, &new_in, &out, &other] {
            Cache::write_atomic(p, &[0u8; 10]).unwrap();
        }
        // 上限に余裕があっても、古い generation だけは消す。
        assert_eq!(cache.evict(u64::MAX).unwrap(), 10);
        assert!(!old_in.exists());
        assert!(new_in.exists() && out.exists() && other.exists());
    }

    #[test]
    fn evict_ignores_temp_files() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = Cache::new(tmp.path(), "/cache");
        let t = tmp.path().join("tc").join(format!("{TMP_PREFIX}x"));
        fs::create_dir_all(t.parent().unwrap()).unwrap();
        fs::write(&t, [0u8; 100]).unwrap();
        assert_eq!(cache.evict(0).unwrap(), 0);
        assert!(t.exists());
    }

    #[test]
    fn sandbox_path() {
        let cache = Cache::new("/var/lib/mofe-judge/cache", "/cache");
        let p = cache.testcase_path("u", "01.txt", 7, Kind::Output);
        assert_eq!(
            cache.to_sandbox(&p),
            PathBuf::from("/cache/tc/u/01.txt.7.out")
        );
    }

    #[test]
    fn safe_component() {
        assert!(is_safe_component("01.txt"));
        for bad in ["", ".", "..", "a/b", ".tmp-x"] {
            assert!(!is_safe_component(bad), "{bad}");
        }
    }
}
