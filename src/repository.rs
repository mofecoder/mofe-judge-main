use crate::entities::Problem;
use crate::entities::{Submission, Testcase};
use crate::lang_cmd::LANG_CMD;
use anyhow::Result;
use async_trait::async_trait;
use chrono::prelude::*;
use sqlx::{Acquire, MySqlConnection};

#[async_trait]
pub trait SubmissionRepository: Sized {
    async fn get_submissions(&mut self) -> Result<Submission>;
    async fn update_status(&mut self, id: i64, status: &str) -> Result<u64>;
}

pub struct CafeCoderDb {}

impl CafeCoderDb {
    /// 判定待ちの提出のうち、もっとも古いもの1件を `FOR UPDATE` で取る。
    /// 新しいジャッジ（mofe-judge-worker）と並べて動かすため、自分が実行できる言語
    /// （`LANG_CMD` のキー）の提出だけを取る。それ以外の言語は新しいジャッジが取る。
    pub async fn get_submission(conn: &mut MySqlConnection) -> Result<Submission> {
        let langs: Vec<&str> = LANG_CMD.keys().map(String::as_str).collect();
        let placeholders = vec!["?"; langs.len()].join(", ");
        let sql = format!(
            r#"
            SELECT
                id
                , user_id
                , problem_id
                , path
                , status
                , point
                , execution_time
                , execution_memory
                , compile_error
                , lang
                , created_at
                , updated_at
                , deleted_at
            FROM
                submissions
            WHERE
                (status = 'WJ' OR status = 'WR')
                AND deleted_at IS NULL
                AND lang IN ({placeholders})
            ORDER BY
                updated_at ASC
            LIMIT
                1
            FOR UPDATE
            "#,
        );
        let mut query = sqlx::query_as(&sql);
        for lang in langs {
            query = query.bind(lang);
        }
        let submissions = query.fetch_one(&mut *conn).await?;

        Ok(submissions)
    }

    /// status と一緒に updated_at も今にする（CP、WIP、IE に使う）。
    /// 判定を始めた時刻が残るので、並行運用の終わりに、取り残された CP / WIP を
    /// `updated_at` の古さで見分けられる（docs/go-judge/decisions.md の S9a）。
    /// sqlx は接続時に time_zone を '+00:00' にするので、NOW(6) は Rails と同じ UTC。
    pub async fn update_status(conn: &mut MySqlConnection, id: i64, status: &str) -> Result<u64> {
        let result = sqlx::query!(
            r#"
            UPDATE submissions
            SET
                status = ?
                , updated_at = NOW(6)
            WHERE
                id = ?
            "#,
            status,
            id,
        )
        .execute(&mut *conn)
        .await?;
        Ok(result.rows_affected())
    }

    pub async fn fetch_problem(conn: &mut MySqlConnection, problem_id: i64) -> Result<Problem> {
        let conn = conn.acquire().await?;

        let problems = sqlx::query_as!(
            Problem,
            r#"
                SELECT
                    id
                    , slug
                    , name
                    , contest_id
                    , writer_user_id
                    , position
                    , uuid
                    , difficulty
                    , `statement`
                    , `constraints`
                    , input_format
                    , output_format
                    , created_at
                    , updated_at
                    , deleted_at
                    , checker_path
                    , execution_time_limit
                FROM
                    problems
                WHERE
                    id = ?
                    AND deleted_at IS NULL
            "#,
            problem_id,
        )
        .fetch_one(&mut *conn)
        .await?;
        Ok(problems)
    }

    pub async fn fetch_testcases(
        conn: &mut MySqlConnection,
        problem_id: i64,
    ) -> Result<Vec<Testcase>> {
        let conn = conn.acquire().await?;

        let testcases = sqlx::query_as!(
            Testcase,
            r#"
            SELECT
                id
                , problem_id
                , name
                , input
                , output
                , explanation
                , created_at
                , updated_at
                , deleted_at
            FROM
                testcases
            WHERE
                problem_id = ?
                AND deleted_at IS NULL
            "#,
            problem_id,
        )
        .fetch_all(&mut *conn)
        .await?;
        Ok(testcases)
    }

    pub async fn delete_testcase_results(conn: &mut MySqlConnection, submit_id: i64) -> Result<()> {
        let conn = conn.acquire().await?;

        sqlx::query(
            r#"
            UPDATE
                testcase_results
            SET
                deleted_at = ?
            WHERE
                submission_id = ?
                AND deleted_at IS NULL
            "#,
        )
        .bind(Local::now().naive_local())
        .bind(submit_id)
        .execute(&mut *conn)
        .await?;

        Ok(())
    }
}
