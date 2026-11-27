//! testcase_results の書き込み。

use super::{Db, DbError, Lease, LeaseTarget, Result};

impl Db {
    /// 提出の行をロックしてトークンを確かめてから INSERT する。
    /// トークンが変わっていれば（リジャッジ）ロールバックして LostLease。
    pub async fn insert_testcase_result(
        &self,
        lease: &Lease,
        testcase_id: i64,
        status: &str,
        score: Option<i64>,
        execution_time: i32,
        execution_memory: i32,
    ) -> Result<()> {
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
                created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, NOW(6), NOW(6))",
            lease.id,
            testcase_id,
            status,
            score,
            execution_time,
            execution_memory,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
