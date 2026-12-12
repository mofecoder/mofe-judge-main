//! ジャッジの準備で読む問題とテストケース。

use std::collections::HashMap;

use super::{Db, DbError, Result};
use crate::judge::scoring::{AggregateType, TestcaseSet};
use crate::lang::request::{
    MEMORY_LIMIT_MB_MAX, MEMORY_LIMIT_MB_MIN, MEMORY_LIMIT_MB_STEP, memory_limit_from_mb,
};

/// `problems.checker_path` が NULL のときの checker（source バケット内のパス）。
pub const DEFAULT_CHECKER_PATH: &str = "checker_sources/wcmp.cpp";

/// `problems.judge_type`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JudgeType {
    /// 通常の問題（出力を checker にかける）
    Batch,
    /// 提出と interactor をパイプでつなぐ
    Interactive,
}

impl JudgeType {
    pub fn from_db(s: &str) -> Option<Self> {
        match s {
            "batch" => Some(Self::Batch),
            "interactive" => Some(Self::Interactive),
            _ => None,
        }
    }
}

/// ジャッジに使う問題の列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub id: i64,
    pub uuid: String,
    /// ミリ秒。
    pub execution_time_limit: i32,
    /// 提出の実行のメモリ上限（バイト）。`problems.execution_memory_limit`（MB）を
    /// [`memory_limit_from_mb`] で換算したもの。
    pub memory_limit: u64,
    pub checker_path: String,
    /// TLE ノックアウトを使えるか（NULL はデフォルト。`judge::knockout::enabled`）
    pub tle_knockout: Option<bool>,
    pub judge_type: JudgeType,
    /// interactor のソース（source バケット内のパス。空文字は None）
    pub interactor_path: Option<String>,
}

/// 削除されていないテストケース1件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Testcase {
    pub id: i64,
    pub name: String,
}

impl Db {
    pub async fn problem(&self, problem_id: i64) -> Result<Problem> {
        super::timed(async {
            let row = sqlx::query!(
                "SELECT uuid, execution_time_limit, execution_memory_limit, checker_path,
                        tle_knockout AS `tle_knockout: bool`, judge_type, interactor_path
                 FROM problems WHERE id = ?",
                problem_id
            )
            .fetch_one(&self.pool)
            .await?;
            Ok(Problem {
                id: problem_id,
                uuid: row.uuid.ok_or_else(|| {
                    DbError::Data(format!("problem {problem_id} の uuid が NULL"))
                })?,
                execution_time_limit: row.execution_time_limit,
                // 許されない値は IE にする（上限なしで動かしたり、予約できない量を待ち続けたりしないため）。
                memory_limit: memory_limit_from_mb(row.execution_memory_limit).ok_or_else(|| {
                    DbError::Data(format!(
                        "problem {problem_id} の execution_memory_limit が不正: {}（{MEMORY_LIMIT_MB_MIN}〜{MEMORY_LIMIT_MB_MAX} MB、{MEMORY_LIMIT_MB_STEP} MB 刻み）",
                        row.execution_memory_limit
                    ))
                })?,
                checker_path: row
                    .checker_path
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| DEFAULT_CHECKER_PATH.into()),
                tle_knockout: row.tle_knockout,
                // 知らない値は IE にする（backend が新しい方式を足したのに worker が古いとき）。
                judge_type: JudgeType::from_db(&row.judge_type).ok_or_else(|| {
                    DbError::Data(format!(
                        "problem {problem_id} の judge_type が不明: {}",
                        row.judge_type
                    ))
                })?,
                interactor_path: row.interactor_path.filter(|p| !p.is_empty()),
            })
        })
        .await
    }

    /// 削除されていないテストケースを id 順に。
    pub async fn testcases(&self, problem_id: i64) -> Result<Vec<Testcase>> {
        super::timed(async {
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
        })
        .await
    }

    /// 削除されていない testcase_sets と、それぞれのテストケース（削除されていないもの）。
    pub async fn testcase_sets(&self, problem_id: i64) -> Result<Vec<TestcaseSet>> {
        super::timed(async {
            let sets = sqlx::query!(
                "SELECT id, points, aggregate_type FROM testcase_sets
                 WHERE problem_id = ? AND deleted_at IS NULL
                 ORDER BY id",
                problem_id
            )
            .fetch_all(&self.pool)
            .await?;
            let links = sqlx::query!(
                "SELECT tts.testcase_set_id, tts.testcase_id
                 FROM testcase_testcase_sets tts
                 INNER JOIN testcases t ON t.id = tts.testcase_id
                 WHERE t.problem_id = ? AND tts.deleted_at IS NULL AND t.deleted_at IS NULL
                 ORDER BY tts.testcase_id",
                problem_id
            )
            .fetch_all(&self.pool)
            .await?;
            let mut members: HashMap<i64, Vec<i64>> = HashMap::new();
            for l in links {
                members
                    .entry(l.testcase_set_id)
                    .or_default()
                    .push(l.testcase_id);
            }
            sets.into_iter()
                .map(|s| {
                    Ok(TestcaseSet {
                        id: s.id,
                        points: s.points.into(),
                        aggregate: AggregateType::from_db(s.aggregate_type).ok_or_else(|| {
                            DbError::Data(format!(
                                "testcase_set {} の aggregate_type が不明: {}",
                                s.id, s.aggregate_type
                            ))
                        })?,
                        testcase_ids: members.remove(&s.id).unwrap_or_default(),
                    })
                })
                .collect()
        })
        .await
    }
}
