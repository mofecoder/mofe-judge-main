//! 判定の準備で読む問題とテストケース。

use super::{Db, DbError, Result};

/// `problems.checker_path` が NULL のときの checker（source バケット内のパス）。
pub const DEFAULT_CHECKER_PATH: &str = "checker_sources/wcmp.cpp";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub uuid: String,
    /// ミリ秒。
    pub execution_time_limit: i32,
    pub checker_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Testcase {
    pub id: i64,
    pub name: String,
}

impl Db {
    pub async fn problem(&self, problem_id: i64) -> Result<Problem> {
        let row = sqlx::query!(
            "SELECT uuid, execution_time_limit, checker_path FROM problems WHERE id = ?",
            problem_id
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(Problem {
            uuid: row
                .uuid
                .ok_or_else(|| DbError::Data(format!("problem {problem_id} の uuid が NULL")))?,
            execution_time_limit: row.execution_time_limit,
            checker_path: row
                .checker_path
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| DEFAULT_CHECKER_PATH.into()),
        })
    }

    /// 削除されていないテストケースを id 順に。
    pub async fn testcases(&self, problem_id: i64) -> Result<Vec<Testcase>> {
        let rows = sqlx::query!(
            "SELECT id, name FROM testcases
             WHERE problem_id = ? AND deleted_at IS NULL
             ORDER BY id",
            problem_id
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(Testcase {
                    id: r.id,
                    name: r.name.ok_or_else(|| {
                        DbError::Data(format!("testcase {} の name が NULL", r.id))
                    })?,
                })
            })
            .collect()
    }
}
