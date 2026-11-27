//! ①-3 ジョブの確保。

use super::{Db, DbError, JudgeToken, Lease, LeaseTarget, MAX_ATTEMPTS, Result};

/// 確保した提出と、判定に使う列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub lease: Lease,
    pub user_id: i32,
    pub problem_id: i64,
    pub path: String,
    pub lang: String,
    pub judge_attempts: i8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcquireOutcome {
    Acquired(Job),
    /// 確保したが試行回数が上限を超えたので IE にして解放した。
    GaveUp {
        submission_id: i64,
    },
    /// 取れる提出が無い。
    Empty,
}

impl Db {
    /// lease 切れの回収 → 通常のジョブの順に試す。両方0行なら、すぐにもう1回だけ試す
    /// （同時に同じ行を狙って負けた場合、次の行が残っているかもしれないため）。
    pub async fn acquire(&self) -> Result<AcquireOutcome> {
        for _ in 0..2 {
            let token = JudgeToken::generate();
            if self.try_reclaim(&token).await? || self.try_take_new(&token).await? {
                return self.load_acquired(token).await;
            }
        }
        Ok(AcquireOutcome::Empty)
    }

    /// (a) lease が切れた提出を回収する。
    async fn try_reclaim(&self, token: &JudgeToken) -> Result<bool> {
        let r = sqlx::query!(
            "UPDATE submissions
             SET judge_token = ?, judge_worker = ?,
                 lease_until = NOW(6) + INTERVAL 90 SECOND,
                 judge_attempts = judge_attempts + 1
             WHERE judge_token IS NOT NULL AND lease_until < NOW(6) AND deleted_at IS NULL
             ORDER BY lease_until
             LIMIT 1",
            token.as_str(),
            self.worker_id,
        )
        .execute(&self.pool)
        .await?;
        Ok(r.rows_affected() > 0)
    }

    /// (b) 判定待ちの提出を取る。WJ を WR（リジャッジ）より先に、古い順に。
    /// 新規とリジャッジ後は judge_attempts が 0 なので 1 になる。abandon の後は数え続ける。
    async fn try_take_new(&self, token: &JudgeToken) -> Result<bool> {
        let r = sqlx::query!(
            "UPDATE submissions
             SET judge_token = ?, judge_worker = ?,
                 lease_until = NOW(6) + INTERVAL 90 SECOND,
                 judge_attempts = judge_attempts + 1
             WHERE judge_token IS NULL AND status IN ('WJ', 'WR') AND deleted_at IS NULL
             ORDER BY (status = 'WR'), updated_at
             LIMIT 1",
            token.as_str(),
            self.worker_id,
        )
        .execute(&self.pool)
        .await?;
        Ok(r.rows_affected() > 0)
    }

    /// 確保した行を読み、前回の testcase_results を消す（同じトランザクション）。
    /// 試行回数が上限を超えていれば IE にして解放する。
    async fn load_acquired(&self, token: JudgeToken) -> Result<AcquireOutcome> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query!(
            "SELECT id, user_id, problem_id, path, lang, status, judge_attempts
             FROM submissions
             WHERE judge_token = ? AND deleted_at IS NULL
             FOR UPDATE",
            token.as_str(),
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::LostLease)?;

        sqlx::query!(
            "DELETE FROM testcase_results WHERE submission_id = ?",
            row.id
        )
        .execute(&mut *tx)
        .await?;

        if row.judge_attempts > MAX_ATTEMPTS {
            sqlx::query!(
                "UPDATE submissions
                 SET status = 'IE', judge_token = NULL, lease_until = NULL, updated_at = NOW(6)
                 WHERE id = ? AND judge_token = ?",
                row.id,
                token.as_str(),
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            tracing::warn!(
                submission_id = row.id,
                attempts = row.judge_attempts,
                "試行回数の上限を超えたので IE にした"
            );
            return Ok(AcquireOutcome::GaveUp {
                submission_id: row.id,
            });
        }
        tx.commit().await?;

        // 回収した提出は CP / WIP のことがある。リジャッジ（WR）以外は WJ に戻す。
        let requeue_status = if row.status == "WR" { "WR" } else { "WJ" }.to_string();
        Ok(AcquireOutcome::Acquired(Job {
            lease: Lease {
                target: LeaseTarget::Submissions,
                id: row.id,
                token,
                requeue_status,
            },
            user_id: row.user_id,
            problem_id: row.problem_id,
            path: row.path,
            lang: row.lang,
            judge_attempts: row.judge_attempts,
        }))
    }
}
