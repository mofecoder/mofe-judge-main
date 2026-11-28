//! testcase_results の書き込み。

use super::{Db, DbError, Lease, LeaseTarget, Result};

/// testcase_results に書く1行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewTestcaseResult<'a> {
    pub testcase_id: i64,
    pub status: &'a str,
    pub score: Option<i64>,
    pub execution_time: i32,
    pub execution_memory: i32,
    /// 保存した出力のメタ情報の JSON（デバッグ提出のときだけ。S7b）
    pub outputs: Option<&'a str>,
}

impl Db {
    /// 提出の行をロックしてトークンを確かめてから INSERT する。
    /// トークンが変わっていれば（リジャッジ）ロールバックして LostLease。
    pub async fn insert_testcase_result(
        &self,
        lease: &Lease,
        row: &NewTestcaseResult<'_>,
    ) -> Result<()> {
        super::timed(async {
            debug_assert_eq!(lease.target, LeaseTarget::Submissions);
            let mut tx = self.pool.begin().await?;
            let r = sqlx::query!(
                "UPDATE submissions SET updated_at = updated_at
                 WHERE id = ? AND judge_token = ? AND deleted_at IS NULL",
                lease.id,
                lease.token.as_str(),
            )
            .execute(&mut *tx)
            .await?;
            if r.rows_affected() == 0 {
                tx.rollback().await?;
                return Err(DbError::LostLease);
            }
            sqlx::query!(
                "INSERT INTO testcase_results
                   (submission_id, testcase_id, status, score, execution_time, execution_memory,
                    outputs, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, NOW(6), NOW(6))",
                lease.id,
                row.testcase_id,
                row.status,
                row.score,
                row.execution_time,
                row.execution_memory,
                row.outputs,
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(())
        })
        .await
    }
}
