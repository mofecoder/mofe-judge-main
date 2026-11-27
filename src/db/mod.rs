//! 提出の確保・延長・解放（詳細設計 ①-3／①-4）と、判定に使う読み取り。
//!
//! すべての UPDATE は `judge_token` と `deleted_at IS NULL` を条件に持ち、
//! 0行なら [`DbError::LostLease`] を返す（リジャッジや削除で lease を失った合図。判定を中止する）。
//! 時刻は DB の `NOW(6)` を使う。

mod acquire;
mod lease;
mod problem;
mod queue;
mod results;
mod worker;

use std::fmt;
use std::str::FromStr;

use sqlx::MySqlPool;
use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions};

pub use acquire::{AcquireOutcome, Job};
pub use lease::Verdict;
pub use problem::{DEFAULT_CHECKER_PATH, Problem, Testcase};
pub use results::NewTestcaseResult;
pub use worker::WorkerInfo;

/// lease の長さ（秒）。SQL の `INTERVAL 90 SECOND` と同じ値。
pub const LEASE_SECONDS: u64 = 90;
/// これを超えて確保されたら IE にする。
pub const MAX_ATTEMPTS: i8 = 3;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// 0行。lease を失った（リジャッジ・削除・期限切れで他の worker が回収）。
    #[error("lease を失った")]
    LostLease,
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error("{0}")]
    Data(String),
}

pub type Result<T, E = DbError> = std::result::Result<T, E>;

/// `submissions.judge_token`。ULID（26文字）。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct JudgeToken(String);

impl JudgeToken {
    pub fn generate() -> Self {
        Self(ulid::Ulid::generate().to_string())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for JudgeToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// lease を持つテーブル（詳細設計 ②-8 のジョブの種類）。S10 で `CodeTests` を足す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeaseTarget {
    Submissions,
}

/// 確保したジョブ。以後の UPDATE はすべてこれを条件にする。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub target: LeaseTarget,
    /// target の行の id
    pub id: i64,
    pub token: JudgeToken,
    /// [`Db::abandon`] で戻す status（`WJ` か `WR`）。
    pub requeue_status: String,
}

#[derive(Debug, Clone)]
pub struct Db {
    pub pool: MySqlPool,
    pub worker_id: String,
}

impl Db {
    pub async fn connect(url: &str, worker_id: String, max_connections: u32) -> Result<Self> {
        let options = MySqlConnectOptions::from_str(url)?.found_rows(true);
        let pool = MySqlPoolOptions::new()
            .max_connections(max_connections)
            .connect_with(options)
            .await?;
        Ok(Self::new(pool, worker_id))
    }

    pub fn new(pool: MySqlPool, worker_id: String) -> Self {
        Self { pool, worker_id }
    }
}

/// UPDATE の結果が0行なら LostLease。
fn expect_one(rows: u64) -> Result<()> {
    if rows == 0 {
        Err(DbError::LostLease)
    } else {
        Ok(())
    }
}
