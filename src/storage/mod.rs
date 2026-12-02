//! GCS からのテストケース・checker の取得と、手元のキャッシュ。

mod cache;
mod checker;
mod gcs;
mod outputs;
mod testcases;

pub use cache::{Cache, Kind};
pub use checker::checker_key;
pub use gcs::{Gcs, GcsError, Object};
pub use outputs::OutputStore;
pub use testcases::{StorageError, TestcaseFiles, sync_testcases};
