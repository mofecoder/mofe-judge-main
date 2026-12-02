//! 提出とコードテストの確保・延長・解放と、ジャッジに使う読み取り。
//!
//! すべての UPDATE は `judge_token` と `deleted_at IS NULL`（code_tests には無い）を条件に持ち、
//! 0行なら [`DbError::LostLease`] を返す（リジャッジや削除で lease を失った合図。ジャッジを中止する）。
//! 時刻は DB の `NOW(6)` を使う。

mod acquire;
mod lease;
mod problem;
mod queue;
mod results;
mod shadow;
mod worker;

use std::fmt;
use std::future::Future;
use std::str::FromStr;
use std::time::Duration;

use sqlx::MySqlPool;
use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions};

pub use acquire::{AcquireOutcome, CodeTestJob, Job, SubmissionJob};
pub use lease::{CodeTestVerdict, Verdict};
pub use problem::{DEFAULT_CHECKER_PATH, JudgeType, Problem, Testcase};
pub use results::NewTestcaseResult;
pub use shadow::{ShadowSubmission, ShadowTestcaseResult};
pub use worker::WorkerInfo;

/// lease の長さ（秒）。SQL の `INTERVAL 90 SECOND` と同じ値。
pub const LEASE_SECONDS: u64 = 90;
/// これを超えて確保されたら IE にする。
pub const MAX_ATTEMPTS: i8 = 3;

/// プールから接続を取るのを待つ上限（新しい接続の確立と ping を含む）。sqlx のデフォルトは 30 秒。
pub const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);
/// 使っていない接続を閉じるまでの時間。GCE は 10 分使われていない TCP 接続を黙って落とす
/// （decisions.md の「インフラ」）ので、それより短くする。sqlx のデフォルトは 10 分。
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(4 * 60);
/// DB の操作 1 つ（[`Db`] のメソッド 1 回）の上限。sqlx には実行中のクエリのタイムアウトが無く、
/// 回線が黙って切れると TCP の再送が終わるまで（十数分）待ってしまうため、クライアント側で切る。
pub const OP_TIMEOUT: Duration = Duration::from_secs(30);

/// DB の操作の失敗。
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// 0行。lease を失った（リジャッジ・削除・期限切れで他の worker が回収）。
    #[error("lease を失った")]
    LostLease,
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error("{0}")]
    Data(String),
    /// [`OP_TIMEOUT`] を超えた（DB が応答しない）。一時的な失敗として扱う。
    #[error("DB の操作が {0:?} で終わらない")]
    Timeout(Duration),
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

/// lease を持つテーブル。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeaseTarget {
    Submissions,
    /// コードテスト
    CodeTests,
}

/// 確保したジョブ。以後の UPDATE はすべてこれを条件にする。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub target: LeaseTarget,
    /// target の行の id
    pub id: i64,
    pub token: JudgeToken,
    /// [`Db::abandon`] で戻す status（`WJ` か `WR`。コードテストは常に `WJ`）。
    pub requeue_status: String,
}

/// DB の操作。接続のプールと、`judge_worker` などに書く worker_id を持つ。
#[derive(Debug, Clone)]
pub struct Db {
    pub pool: MySqlPool,
    pub worker_id: String,
    /// 取らない提出の lang をカンマでつないだもの（`FIND_IN_SET` に渡す）。空なら全部取る。
    /// 旧ジャッジと並べて動かすとき（`[worker] legacy_judge`）に、旧ジャッジの言語を入れる。
    excluded_langs: String,
}

impl Db {
    pub async fn connect(url: &str, worker_id: String, max_connections: u32) -> Result<Self> {
        let options = MySqlConnectOptions::from_str(url)?.found_rows(true);
        let pool = MySqlPoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(ACQUIRE_TIMEOUT)
            .idle_timeout(IDLE_TIMEOUT)
            .connect_with(options)
            .await?;
        Ok(Self::new(pool, worker_id))
    }

    pub fn new(pool: MySqlPool, worker_id: String) -> Self {
        Self {
            pool,
            worker_id,
            excluded_langs: String::new(),
        }
    }

    /// これらの lang のジャッジ待ちの提出を取らない（ジャッジ待ちの詰まりにも数えない）。
    /// lang に `,` を含むものは渡せない（languages.toml の検証で防いでいる）。
    pub fn excluding_langs<'a>(mut self, langs: impl IntoIterator<Item = &'a str>) -> Self {
        let langs: Vec<&str> = langs.into_iter().collect();
        assert!(
            langs.iter().all(|l| !l.is_empty() && !l.contains(',')),
            "除く lang は空でなく `,` を含まない: {langs:?}"
        );
        self.excluded_langs = langs.join(",");
        self
    }

    pub fn excluded_langs(&self) -> &str {
        &self.excluded_langs
    }
}

/// DB の操作に [`OP_TIMEOUT`] を付ける。[`Db`] の公開メソッドはすべてこれを通す。
/// タイムアウトしたら future を捨てる。使っていた接続は sqlx がプールに戻す前に ping で確かめ、
/// だめなら閉じる。
async fn timed<T>(op: impl Future<Output = Result<T>>) -> Result<T> {
    match tokio::time::timeout(OP_TIMEOUT, op).await {
        Ok(r) => r,
        Err(_) => Err(DbError::Timeout(OP_TIMEOUT)),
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
