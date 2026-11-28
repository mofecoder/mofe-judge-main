//! judge_workers（詳細設計 ①-5 の3）: 起動時の登録、heartbeat、ベンチマークの結果。

use super::{Db, DbError, Result};

/// 起動時に登録する worker の情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerInfo {
    pub hostname: String,
    pub image_tag: String,
    pub cpu_model: Option<String>,
    pub slots: i32,
}

impl Db {
    /// 登録する（同じ id があれば上書きする）。started_at と heartbeat_at は今。
    /// accepting は新しい行なら既定（1）、既にある行なら手で切り替えた値をそのまま残す。
    pub async fn register_worker(&self, info: &WorkerInfo) -> Result<()> {
        super::timed(async {
            sqlx::query!(
                "INSERT INTO judge_workers
                   (id, hostname, image_tag, cpu_model, slots, started_at, heartbeat_at)
                 VALUES (?, ?, ?, ?, ?, NOW(6), NOW(6))
                 ON DUPLICATE KEY UPDATE
                   hostname = VALUES(hostname), image_tag = VALUES(image_tag),
                   cpu_model = VALUES(cpu_model), slots = VALUES(slots), bench_ms = NULL,
                   started_at = NOW(6), heartbeat_at = NOW(6)",
                self.worker_id,
                info.hostname,
                info.image_tag,
                info.cpu_model,
                info.slots,
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }

    /// heartbeat_at を今にし、accepting を返す。行が無ければ DbError::Data（登録し直す）。
    pub async fn heartbeat(&self) -> Result<bool> {
        super::timed(async {
            sqlx::query!(
                "UPDATE judge_workers SET heartbeat_at = NOW(6) WHERE id = ?",
                self.worker_id
            )
            .execute(&self.pool)
            .await?;
            let accepting = sqlx::query_scalar!(
                "SELECT accepting FROM judge_workers WHERE id = ?",
                self.worker_id
            )
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| DbError::Data(format!("judge_workers に {} が無い", self.worker_id)))?;
            Ok(accepting != 0)
        })
        .await
    }

    pub async fn set_bench_ms(&self, bench_ms: i32) -> Result<()> {
        super::timed(async {
            sqlx::query!(
                "UPDATE judge_workers SET bench_ms = ? WHERE id = ?",
                bench_ms,
                self.worker_id
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }
}
