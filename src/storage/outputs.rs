//! デバッグ提出の出力の保存先。GCS の専用バケット（lifecycle で3日で消える）。
//! R2 などに替えるときは、ここだけを直す。

use bytes::Bytes;

use super::{Gcs, GcsError};
use crate::config::GcsConfig;

/// デバッグ提出の出力の保存先（GCS の出力のバケット）。
pub struct OutputStore {
    gcs: Gcs,
    bucket: String,
}

impl OutputStore {
    /// `output_bucket` が空なら None（出力を保存しない）。
    pub async fn new(config: &GcsConfig) -> Result<Option<Self>, GcsError> {
        if config.output_bucket.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            gcs: Gcs::new(config).await?,
            bucket: config.output_bucket.clone(),
        }))
    }

    pub fn bucket(&self) -> &str {
        &self.bucket
    }

    /// `name` に保存する（GCS と同じ再試行をする）。
    pub async fn put(&self, name: &str, data: Bytes) -> Result<(), GcsError> {
        self.gcs.upload(&self.bucket, name, data).await
    }
}
