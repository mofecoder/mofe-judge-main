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
    /// 何を保存するか（NULL は保存しない、`all` はデバッグ提出。S7b）
    pub output_capture: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcquireOutcome {
    Acquired(Job),
    /// 確保したが試行回数が上限を超えたので IE にして解放した。
    GaveUp {
        submission_id: i64,
        problem_id: i64,
        /// 確保した回数（上限を超えた値）
        attempts: i8,
    },
    /// 取れる提出が無い。
    Empty,
}

/// 1回の `acquire` で確保を試す回数。
const ACQUIRE_TRIES: usize = 3;

/// ロックの競合（1213 デッドロック、1205 ロック待ちのタイムアウト）か。
/// どちらもその文は取り消されているので、やり直せばよい。
fn is_lock_conflict(e: &DbError) -> bool {
    let DbError::Sqlx(e) = e else { return false };
    e.as_database_error()
        .and_then(|d| d.try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>())
        .is_some_and(|d| matches!(d.number(), 1205 | 1213))
}

impl Db {
    /// lease 切れの回収 → WJ → WR（リジャッジ）の順に試す。
    ///
    /// 取れなかったら、すぐにもう1回試す（同時に同じ行を狙って負けた場合、次の行が残っている
    /// かもしれないため）。ロックの競合と、確保した直後にリジャッジされた（`load_acquired` が
    /// 0行）場合も、その回は取れなかったものとしてやり直す。`ACQUIRE_TRIES` 回とも取れなければ
    /// Empty（slot はすぐに次を試す）。
    pub async fn acquire(&self) -> Result<AcquireOutcome> {
        super::timed(async {
            for _ in 0..ACQUIRE_TRIES {
                let token = JudgeToken::generate();
                match self.try_take(&token).await {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(e) if is_lock_conflict(&e) => {
                        tracing::debug!("確保でロックが競合した（やり直す）: {e}");
                        continue;
                    }
                    Err(e) => return Err(e),
                }
                match self.load_acquired_retrying(&token).await {
                    Err(DbError::LostLease) => {
                        tracing::debug!("確保した直後に lease を失った（やり直す）");
                    }
                    r => return r,
                }
            }
            Ok(AcquireOutcome::Empty)
        })
        .await
    }

    async fn try_take(&self, token: &JudgeToken) -> Result<bool> {
        Ok(self.try_reclaim(token).await?
            || self.try_take_status(token, "WJ").await?
            || self.try_take_status(token, "WR").await?)
    }

    /// `load_acquired` をロックの競合のときだけやり直す（行はもうこのトークンで確保している）。
    async fn load_acquired_retrying(&self, token: &JudgeToken) -> Result<AcquireOutcome> {
        let mut tries = 0;
        loop {
            tries += 1;
            match self.load_acquired(token.clone()).await {
                Err(e) if tries < ACQUIRE_TRIES && is_lock_conflict(&e) => {
                    tracing::debug!("確保した行の読み込みでロックが競合した（やり直す）: {e}");
                }
                r => return r,
            }
        }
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

    /// (b) 判定待ちの提出（`status` は WJ か WR）を古い順に取る。
    /// WJ と WR を1つの文で `ORDER BY (status = 'WR'), updated_at` にすると index
    /// `[status, updated_at]` が使えず、判定待ちの行をすべて読んでロックするので、分けて呼ぶ。
    /// 新規とリジャッジ後は judge_attempts が 0 なので 1 になる。abandon の後は数え続ける。
    /// 旧ジャッジの言語（`excluded_langs`。S8b）の行は index の順に読んで飛ばす。
    /// lease 切れの回収（`try_reclaim`）はこの worker たちが取った行しか対象にしないので除かない。
    async fn try_take_status(&self, token: &JudgeToken, status: &str) -> Result<bool> {
        let r = sqlx::query!(
            "UPDATE submissions
             SET judge_token = ?, judge_worker = ?,
                 lease_until = NOW(6) + INTERVAL 90 SECOND,
                 judge_attempts = judge_attempts + 1
             WHERE status = ? AND judge_token IS NULL AND deleted_at IS NULL
               AND (? = '' OR FIND_IN_SET(lang, ?) = 0)
             ORDER BY updated_at
             LIMIT 1",
            token.as_str(),
            self.worker_id,
            status,
            self.excluded_langs,
            self.excluded_langs,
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
            "SELECT id, user_id, problem_id, path, lang, status, judge_attempts, output_capture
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
                 WHERE id = ? AND judge_token = ? AND deleted_at IS NULL",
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
                problem_id: row.problem_id,
                attempts: row.judge_attempts,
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
            output_capture: row.output_capture,
        }))
    }
}
