//! テストケースをキャッシュにそろえる。

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;

use super::cache::{Cache, Kind, is_safe_component};
use super::gcs::{Gcs, GcsError};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error(transparent)]
    Gcs(#[from] GcsError),
    #[error("キャッシュ: {0}")]
    Io(#[from] io::Error),
    #[error("テストケース {0} が GCS に無い")]
    MissingTestcase(String),
    #[error("パスに使えない名前: {0:?}")]
    BadName(String),
}

/// go-judge から見えるパス（`/cache/…`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestcaseFiles {
    pub name: String,
    pub input: PathBuf,
    pub output: PathBuf,
}

/// `names` の入力と出力をキャッシュにそろえる。
///
/// `input/` と `output/` を1回ずつ一覧し、generation が手元と違うものだけ取得する。
/// 同じ uuid は同時に1つしか動かない。
///
/// 古い generation のファイルはここでは消さない。同じ問題をジャッジ中の別の slot が使っている
/// ことがあるため（ジャッジ中にテストケースを差し替えたとき）。ジャッジが無いときに [`Cache::evict`]
/// が消す。
pub async fn sync_testcases(
    gcs: &Gcs,
    cache: &Cache,
    bucket: &str,
    uuid: &str,
    names: &[String],
) -> Result<Vec<TestcaseFiles>, StorageError> {
    if !is_safe_component(uuid) {
        return Err(StorageError::BadName(uuid.into()));
    }
    if let Some(bad) = names.iter().find(|n| !is_safe_component(n)) {
        return Err(StorageError::BadName(bad.clone()));
    }
    let _guard = cache.lock_problem(uuid).await;

    let mut out: Vec<TestcaseFiles> = names
        .iter()
        .map(|n| TestcaseFiles {
            name: n.clone(),
            input: PathBuf::new(),
            output: PathBuf::new(),
        })
        .collect();

    for kind in [Kind::Input, Kind::Output] {
        let prefix = format!("{uuid}/{}/", kind.gcs_dir());
        let remote: HashMap<String, i64> = gcs
            .list(bucket, &prefix)
            .await?
            .into_iter()
            .filter_map(|o| Some((o.name.strip_prefix(&prefix)?.to_string(), o.generation)))
            .collect();

        for tc in &mut out {
            let generation = *remote
                .get(&tc.name)
                .ok_or_else(|| StorageError::MissingTestcase(format!("{prefix}{}", tc.name)))?;
            let path = cache.testcase_path(uuid, &tc.name, generation, kind);
            if !Cache::touch(&path)? {
                let data = gcs
                    .get(bucket, &format!("{prefix}{}", tc.name), Some(generation))
                    .await?;
                Cache::write_atomic(&path, &data)?;
            }
            let sandbox = cache.to_sandbox(&path);
            match kind {
                Kind::Input => tc.input = sandbox,
                Kind::Output => tc.output = sandbox,
            }
        }
    }
    Ok(out)
}
