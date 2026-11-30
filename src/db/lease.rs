//! ①-4 lease の延長と解放、判定中の status。
//!
//! どれも [`Lease::target`] でテーブルを振り分ける。code_tests（S10）には `deleted_at` が無い
//! （backend が古い行を物理削除する。消えたら0行で LostLease）。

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

/// code_tests に書く最終結果（S10）。CE は `compile_error` だけ、それ以外の実行の結果は出力と
/// 大きさ、終了コード、時間、メモリ。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeTestVerdict {
    pub status: String,
    /// 先頭 100,000 文字
    pub standard_out: Option<String>,
    pub standard_error: Option<String>,
    /// 元のバイト数（NULL は不明）
    pub stdout_size: Option<i64>,
    pub stderr_size: Option<i64>,
    pub compile_error: Option<String>,
    pub exit_code: Option<i32>,
    /// ms
    pub execution_time: Option<i32>,
    /// KB
    pub execution_memory: Option<i32>,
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
                LeaseTarget::CodeTests => sqlx::query!(
                    "UPDATE code_tests SET lease_until = NOW(6) + INTERVAL 90 SECOND
                     WHERE id = ? AND judge_token = ?",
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
    /// コードテストは status だけ（暫定結果は無い）。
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
                LeaseTarget::CodeTests => sqlx::query!(
                    "UPDATE code_tests SET status = ?, updated_at = NOW(6)
                     WHERE id = ? AND judge_token = ?",
                    v.status,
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
    /// コードテストは status だけ（判定の途中の IE。結果は [`Db::release_code_test`]）。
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
                LeaseTarget::CodeTests => sqlx::query!(
                    "UPDATE code_tests
                     SET status = ?, updated_at = NOW(6), judge_token = NULL, lease_until = NULL
                     WHERE id = ? AND judge_token = ?",
                    v.status,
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
                LeaseTarget::CodeTests => sqlx::query!(
                    "UPDATE code_tests
                     SET status = ?, judge_token = NULL, lease_until = NULL
                     WHERE id = ? AND judge_token = ?",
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

    /// コードテストの最終結果（S10）を書き、同じ UPDATE で lease を手放す。
    pub async fn release_code_test(&self, lease: &Lease, v: &CodeTestVerdict) -> Result<()> {
        debug_assert_eq!(lease.target, LeaseTarget::CodeTests);
        super::timed(async {
            let r = sqlx::query!(
                "UPDATE code_tests
                 SET status = ?, standard_out = ?, standard_error = ?,
                     stdout_size = ?, stderr_size = ?, compile_error = ?, exit_code = ?,
                     execution_time = ?, execution_memory = ?, updated_at = NOW(6),
                     judge_token = NULL, lease_until = NULL
                 WHERE id = ? AND judge_token = ?",
                v.status,
                v.standard_out,
                v.standard_error,
                v.stdout_size,
                v.stderr_size,
                v.compile_error,
                v.exit_code,
                v.execution_time,
                v.execution_memory,
                lease.id,
                lease.token.as_str(),
            )
            .execute(&self.pool)
            .await?;
            expect_one(r.rows_affected())
        })
        .await
    }
}
