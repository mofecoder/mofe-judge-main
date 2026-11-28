//! ①-4 lease の延長と解放、判定中の status。
//!
//! どれも [`Lease::target`] でテーブルを振り分ける（S10 で code_tests のクエリを足す）。

use super::{Db, Lease, LeaseTarget, Result, expect_one};

/// submissions に書く判定の結果（暫定・最終どちらも）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verdict {
    pub status: String,
    pub point: Option<i32>,
    pub execution_time: Option<i32>,
    pub execution_memory: Option<i32>,
    pub compile_error: Option<String>,
}

impl Verdict {
    pub fn status(status: &str) -> Self {
        Self {
            status: status.into(),
            ..Default::default()
        }
    }
}

impl Db {
    /// lease を今から 90 秒に延ばす。
    pub async fn extend(&self, lease: &Lease) -> Result<()> {
        super::timed(async {
            let r = match lease.target {
                LeaseTarget::Submissions => sqlx::query!(
                    "UPDATE submissions SET lease_until = NOW(6) + INTERVAL 90 SECOND
                     WHERE id = ? AND judge_token = ? AND deleted_at IS NULL",
                    lease.id,
                    lease.token.as_str(),
                ),
            }
            .execute(&self.pool)
            .await?;
            expect_one(r.rows_affected())
        })
        .await
    }

    /// 判定中の status（CP、WIP）や暫定結果を書く。lease は持ったまま。
    pub async fn set_status(&self, lease: &Lease, v: &Verdict) -> Result<()> {
        super::timed(async {
            let r = match lease.target {
                LeaseTarget::Submissions => sqlx::query!(
                    "UPDATE submissions
                     SET status = ?, point = ?, execution_time = ?, execution_memory = ?,
                         compile_error = ?, updated_at = NOW(6)
                     WHERE id = ? AND judge_token = ? AND deleted_at IS NULL",
                    v.status,
                    v.point,
                    v.execution_time,
                    v.execution_memory,
                    v.compile_error,
                    lease.id,
                    lease.token.as_str(),
                ),
            }
            .execute(&self.pool)
            .await?;
            expect_one(r.rows_affected())
        })
        .await
    }

    /// 最終結果を書き、同じ UPDATE で lease を手放す。
    pub async fn release(&self, lease: &Lease, v: &Verdict) -> Result<()> {
        super::timed(async {
            let r = match lease.target {
                LeaseTarget::Submissions => sqlx::query!(
                    "UPDATE submissions
                     SET status = ?, point = ?, execution_time = ?, execution_memory = ?,
                         compile_error = ?, updated_at = NOW(6),
                         judge_token = NULL, lease_until = NULL
                     WHERE id = ? AND judge_token = ? AND deleted_at IS NULL",
                    v.status,
                    v.point,
                    v.execution_time,
                    v.execution_memory,
                    v.compile_error,
                    lease.id,
                    lease.token.as_str(),
                ),
            }
            .execute(&self.pool)
            .await?;
            expect_one(r.rows_affected())
        })
        .await
    }

    /// ②-7 のやり直し。lease を手放し、status を確保前（WJ / WR）に戻す。
    /// judge_attempts はそのまま（次の確保で +1 され、上限に数える）。
    pub async fn abandon(&self, lease: &Lease) -> Result<()> {
        super::timed(async {
            let r = match lease.target {
                LeaseTarget::Submissions => sqlx::query!(
                    "UPDATE submissions
                     SET status = ?, judge_token = NULL, lease_until = NULL
                     WHERE id = ? AND judge_token = ? AND deleted_at IS NULL",
                    lease.requeue_status,
                    lease.id,
                    lease.token.as_str(),
                ),
            }
            .execute(&self.pool)
            .await?;
            expect_one(r.rows_affected())
        })
        .await
    }
}
