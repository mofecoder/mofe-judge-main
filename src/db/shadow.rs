//! shadow 比較（S9b）の読み取り。書き込みはしない（読み取り専用のユーザーで動かす）。

use super::{Db, Result};

/// shadow 比較で判定し直す提出と、旧ジャッジの結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShadowSubmission {
    pub id: i64,
    pub problem_id: i64,
    pub path: String,
    pub lang: String,
    pub status: String,
    pub point: Option<i32>,
    pub execution_time: Option<i32>,
    pub execution_memory: Option<i32>,
    /// TLE ノックアウトを選んだ提出（比べない）
    pub tle_knockout: bool,
}

/// 旧ジャッジが書いた testcase_results の1行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShadowTestcaseResult {
    pub testcase_id: i64,
    pub status: String,
    pub execution_time: i32,
    pub execution_memory: i32,
}

impl Db {
    /// id が `from` 以上 `to` 以下の削除されていない提出を、id 順に `limit` 件まで。
    pub async fn shadow_submissions(
        &self,
        from: i64,
        to: i64,
        limit: i64,
    ) -> Result<Vec<ShadowSubmission>> {
        super::timed(async {
            let rows = sqlx::query_as!(
                ShadowSubmission,
                "SELECT id, problem_id, path, lang, status, point, execution_time, execution_memory,
                        tle_knockout AS `tle_knockout: bool`
                 FROM submissions
                 WHERE deleted_at IS NULL AND id BETWEEN ? AND ?
                 ORDER BY id
                 LIMIT ?",
                from,
                to,
                limit,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }

    /// 提出の testcase_results（削除されていないもの）を testcase_id 順に。
    pub async fn shadow_testcase_results(
        &self,
        submission_id: i64,
    ) -> Result<Vec<ShadowTestcaseResult>> {
        super::timed(async {
            let rows = sqlx::query_as!(
                ShadowTestcaseResult,
                "SELECT testcase_id, status, execution_time, execution_memory
                 FROM testcase_results
                 WHERE submission_id = ? AND deleted_at IS NULL
                 ORDER BY testcase_id, id",
                submission_id,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }
}
