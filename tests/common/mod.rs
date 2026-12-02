//! 結合テストの共通部分。環境変数が無ければテストを飛ばす。
#![allow(dead_code, unused_macros)]

use std::str::FromStr;

use mofe_judge_worker::db::{AcquireOutcome, CodeTestJob, Db, Job, SubmissionJob};
use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, Executor, MySqlPool};

const SCHEMA: &str = include_str!("../schema/schema.sql");

/// テストごとの DB を作る。`MOFE_TEST_DB_URL` が無ければテストを飛ばす（`return`）。
macro_rules! test_db {
    () => {
        match TestDb::create().await {
            Some(t) => t,
            None => return,
        }
    };
}

/// 提出を確保できたときのジョブ。
pub fn acquired(o: AcquireOutcome) -> SubmissionJob {
    match o {
        AcquireOutcome::Acquired(Job::Submission(j)) => j,
        other => panic!("確保できなかった: {other:?}"),
    }
}

/// コードテストを確保できたときのジョブ。
pub fn acquired_code_test(o: AcquireOutcome) -> CodeTestJob {
    match o {
        AcquireOutcome::Acquired(Job::CodeTest(j)) => j,
        other => panic!("コードテストを確保できなかった: {other:?}"),
    }
}

pub fn env_or_skip(key: &str) -> Option<String> {
    match std::env::var(key) {
        Ok(v) if !v.is_empty() => Some(v),
        _ => {
            eprintln!("skip: {key} が無い");
            None
        }
    }
}

/// テストごとの DB（`mofe_t_<ulid>`）。最後に [`TestDb::drop_db`] を呼ぶ。
pub struct TestDb {
    base: MySqlConnectOptions,
    name: String,
    pub pool: MySqlPool,
}

impl TestDb {
    pub async fn create() -> Option<Self> {
        let url = env_or_skip("MOFE_TEST_DB_URL")?;
        let base = MySqlConnectOptions::from_str(&url).expect("MOFE_TEST_DB_URL");
        let name = format!(
            "mofe_t_{}",
            ulid::Ulid::generate().to_string().to_lowercase()
        );
        let mut conn = base.connect().await.expect("テスト DB に接続できない");
        conn.execute(AssertSqlSafe(format!("CREATE DATABASE `{name}`")))
            .await
            .unwrap();
        conn.close().await.unwrap();

        let pool = MySqlPoolOptions::new()
            .max_connections(16)
            // 外部キーの先（users、contests）を作らずに済ませる。
            .after_connect(|conn, _| {
                Box::pin(async move {
                    conn.execute("SET FOREIGN_KEY_CHECKS = 0").await?;
                    Ok(())
                })
            })
            .connect_with(base.clone().database(&name).found_rows(true))
            .await
            .unwrap();
        sqlx::raw_sql(SCHEMA)
            .execute(&pool)
            .await
            .expect("schema.sql");
        Some(Self { base, name, pool })
    }

    pub fn db(&self, worker_id: &str) -> Db {
        Db::new(self.pool.clone(), worker_id.into())
    }

    pub async fn drop_db(self) {
        self.pool.close().await;
        let mut conn = self.base.connect().await.unwrap();
        conn.execute(AssertSqlSafe(format!("DROP DATABASE `{}`", self.name)))
            .await
            .unwrap();
    }

    pub async fn insert_problem(&self, uuid: &str, checker_path: Option<&str>) -> i64 {
        sqlx::query(
            "INSERT INTO problems (uuid, difficulty, statement, `constraints`, input_format,
               output_format, checker_path, execution_time_limit, created_at, updated_at)
             VALUES (?, 'easy', '', '', '', '', ?, 1500, NOW(6), NOW(6))",
        )
        .bind(uuid)
        .bind(checker_path)
        .execute(&self.pool)
        .await
        .unwrap()
        .last_insert_id() as i64
    }

    /// `updated_at` は `NOW(6) - age_secs`。
    pub async fn insert_submission(&self, problem_id: i64, status: &str, age_secs: i64) -> i64 {
        sqlx::query(
            "INSERT INTO submissions (user_id, problem_id, path, status, lang, created_at, updated_at)
             VALUES (1, ?, 'src/x.cpp', ?, 'cpp23',
                     NOW(6) - INTERVAL ? SECOND, NOW(6) - INTERVAL ? SECOND)",
        )
        .bind(problem_id)
        .bind(status)
        .bind(age_secs)
        .bind(age_secs)
        .execute(&self.pool)
        .await
        .unwrap()
        .last_insert_id() as i64
    }

    /// コードテスト（S10）。`created_at` は `NOW(6) - age_secs`。
    pub async fn insert_code_test(&self, status: &str, age_secs: i64, stdin: Option<&str>) -> i64 {
        sqlx::query(
            "INSERT INTO code_tests (user_id, path, status, lang, standard_in, created_at, updated_at)
             VALUES (1, 'code_test_sources/x', ?, 'python', ?,
                     NOW(6) - INTERVAL ? SECOND, NOW(6) - INTERVAL ? SECOND)",
        )
        .bind(status)
        .bind(stdin)
        .bind(age_secs)
        .bind(age_secs)
        .execute(&self.pool)
        .await
        .unwrap()
        .last_insert_id() as i64
    }

    pub async fn code_test(&self, id: i64) -> CodeTestRow {
        sqlx::query_as(
            "SELECT status, standard_out, standard_error, stdout_size, stderr_size, compile_error,
                    exit_code, execution_time, execution_memory, judge_token, judge_worker,
                    judge_attempts, lease_until IS NOT NULL AND lease_until > NOW(6) AS leased
             FROM code_tests WHERE id = ?",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn exec(&self, sql: &str) {
        sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
            .execute(&self.pool)
            .await
            .unwrap();
    }

    pub async fn submission(&self, id: i64) -> SubmissionRow {
        sqlx::query_as(
            "SELECT status, judge_token, judge_worker, judge_attempts,
                    lease_until IS NOT NULL AND lease_until > NOW(6) AS leased
             FROM submissions WHERE id = ?",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn count_results(&self, submission_id: i64) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM testcase_results WHERE submission_id = ?")
            .bind(submission_id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

#[derive(Debug, sqlx::FromRow)]
pub struct SubmissionRow {
    pub status: String,
    pub judge_token: Option<String>,
    pub judge_worker: Option<String>,
    pub judge_attempts: i8,
    pub leased: Option<i64>,
}

#[derive(Debug, sqlx::FromRow, PartialEq, Eq)]
pub struct CodeTestRow {
    pub status: String,
    pub standard_out: Option<String>,
    pub standard_error: Option<String>,
    pub stdout_size: Option<i64>,
    pub stderr_size: Option<i64>,
    pub compile_error: Option<String>,
    pub exit_code: Option<i32>,
    pub execution_time: Option<i32>,
    pub execution_memory: Option<i32>,
    pub judge_token: Option<String>,
    pub judge_worker: Option<String>,
    pub judge_attempts: i8,
    pub leased: Option<i64>,
}
