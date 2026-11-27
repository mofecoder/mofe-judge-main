//! 判定で使う読み取りと judge_workers（MOFE_TEST_DB_URL が無ければ飛ばす）。

mod common;

use common::TestDb;
use mofe_judge_worker::db::{AcquireOutcome, Job};
use mofe_judge_worker::judge::job::{Reporter, Stage, SubmissionReporter};
use mofe_judge_worker::judge::method::{Case, CaseResult};
use mofe_judge_worker::judge::pipeline::{JobOutcome, finish};
use mofe_judge_worker::judge::runner::JudgeError;
use mofe_judge_worker::judge::scoring::{AggregateType, TestcaseSet};
use mofe_judge_worker::judge::status::JudgeStatus;

macro_rules! test_db {
    () => {
        match TestDb::create().await {
            Some(t) => t,
            None => return,
        }
    };
}

#[tokio::test]
async fn reads_testcase_sets() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let other = t.insert_problem("v", None).await;
    t.exec(&format!(
        "INSERT INTO testcases (id, problem_id, name, created_at, updated_at, deleted_at) VALUES
           (11, {p}, '01', NOW(6), NOW(6), NULL),
           (12, {p}, '02', NOW(6), NOW(6), NULL),
           (13, {p}, '03', NOW(6), NOW(6), NOW(6)),
           (21, {other}, 'x', NOW(6), NOW(6), NULL);
         INSERT INTO testcase_sets (id, problem_id, name, points, aggregate_type, is_sample,
                                    created_at, updated_at, deleted_at) VALUES
           (1, {p}, 'sample', 0, 0, 1, NOW(6), NOW(6), NULL),
           (2, {p}, 'all', 100, 3, 0, NOW(6), NOW(6), NULL),
           (3, {p}, 'gone', 50, 1, 0, NOW(6), NOW(6), NOW(6)),
           (4, {p}, 'empty', 10, 0, 0, NOW(6), NOW(6), NULL),
           (5, {other}, 'x', 1, 0, 0, NOW(6), NOW(6), NULL);
         INSERT INTO testcase_testcase_sets (testcase_id, testcase_set_id, created_at, updated_at, deleted_at) VALUES
           (11, 1, NOW(6), NOW(6), NULL),
           (12, 2, NOW(6), NOW(6), NULL),
           (11, 2, NOW(6), NOW(6), NULL),
           (13, 2, NOW(6), NOW(6), NULL),
           (12, 1, NOW(6), NOW(6), NOW(6)),
           (21, 5, NOW(6), NOW(6), NULL);"
    ))
    .await;
    let sets = t.db("w").testcase_sets(p).await.unwrap();
    assert_eq!(
        sets,
        vec![
            TestcaseSet {
                id: 1,
                points: 0,
                aggregate: AggregateType::None,
                testcase_ids: vec![11],
            },
            TestcaseSet {
                id: 2,
                points: 100,
                aggregate: AggregateType::Min,
                testcase_ids: vec![11, 12],
            },
            TestcaseSet {
                id: 4,
                points: 10,
                aggregate: AggregateType::None,
                testcase_ids: vec![],
            },
        ]
    );

    t.exec(&format!(
        "INSERT INTO testcase_sets (problem_id, name, points, aggregate_type, is_sample, created_at, updated_at)
         VALUES ({p}, 'bad', 0, 9, 0, NOW(6), NOW(6))"
    ))
    .await;
    assert!(t.db("w").testcase_sets(p).await.is_err());
    t.drop_db().await;
}

fn acquired(o: AcquireOutcome) -> Job {
    match o {
        AcquireOutcome::Acquired(j) => j,
        other => panic!("確保できなかった: {other:?}"),
    }
}

fn case(id: i64) -> Case {
    Case {
        testcase_id: id,
        name: id.to_string(),
        input: Default::default(),
        answer: Default::default(),
    }
}

#[derive(Debug, sqlx::FromRow, PartialEq)]
struct Row {
    status: String,
    point: Option<i32>,
    execution_time: Option<i32>,
    execution_memory: Option<i32>,
    compile_error: Option<String>,
    judge_token: Option<String>,
}

async fn row(t: &TestDb, id: i64) -> Row {
    sqlx::query_as(
        "SELECT status, point, execution_time, execution_memory, compile_error, judge_token
         FROM submissions WHERE id = ?",
    )
    .bind(id)
    .fetch_one(&t.pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn submission_reporter_writes_progress_and_result() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let s = t.insert_submission(p, "WJ", 10).await;
    let db = t.db("w");
    let job = acquired(db.acquire().await.unwrap());
    let sets = vec![TestcaseSet {
        id: 1,
        points: 100,
        aggregate: AggregateType::None,
        testcase_ids: vec![1, 2],
    }];
    let mut rep = SubmissionReporter::new(&db, &job.lease, sets);
    rep.stage(Stage::Compiling).await.unwrap();
    assert_eq!(row(&t, s).await.status, "CP");
    rep.stage(Stage::Running).await.unwrap();
    assert_eq!(row(&t, s).await.status, "WIP");

    let r1 = CaseResult {
        status: JudgeStatus::AC,
        score: None,
        time_ms: 5,
        memory_kb: 100,
    };
    let r2 = CaseResult {
        status: JudgeStatus::TLE,
        score: Some(0),
        time_ms: 1100,
        memory_kb: 50,
    };
    rep.testcase(&case(1), &r1).await.unwrap();
    rep.testcase(&case(2), &r2).await.unwrap();
    rep.provisional(JudgeStatus::TLE).await.unwrap();
    let mid = row(&t, s).await;
    assert_eq!(mid.status, "TLE");
    assert!(
        mid.judge_token.is_some(),
        "暫定結果のあいだはトークンを持つ"
    );
    assert_eq!(t.count_results(s).await, 2);

    rep.finish(&[(case(1), r1), (case(2), r2)]).await.unwrap();
    assert_eq!(
        row(&t, s).await,
        Row {
            status: "TLE".into(),
            point: Some(0),
            execution_time: Some(1100),
            execution_memory: Some(100),
            compile_error: None,
            judge_token: None,
        }
    );
    t.drop_db().await;
}

#[tokio::test]
async fn compile_error_is_released_with_message() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let s = t.insert_submission(p, "WJ", 10).await;
    let db = t.db("w");
    let job = acquired(db.acquire().await.unwrap());
    let mut rep = SubmissionReporter::new(&db, &job.lease, vec![]);
    // utf8mb3 の列に入らない文字（絵文字）も書ける。
    rep.compile_error("error: 😀 expected ';'").await.unwrap();
    let r = row(&t, s).await;
    assert_eq!(r.status, "CE");
    assert_eq!(r.point, Some(0));
    assert_eq!(r.execution_time, None);
    assert_eq!(
        r.compile_error.as_deref(),
        Some("error: \u{FFFD} expected ';'")
    );
    assert_eq!(r.judge_token, None);
    t.drop_db().await;
}

#[tokio::test]
async fn finish_maps_errors_to_lease_actions() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let db = t.db("w");

    let retry = t.insert_submission(p, "WR", 30).await;
    let job = acquired(db.acquire().await.unwrap());
    assert_eq!(job.lease.id, retry);
    let o = finish(&db, &job.lease, Err(JudgeError::Retry("x".into()))).await;
    assert_eq!(o, JobOutcome::Abandoned("x".into()));
    let r = t.submission(retry).await;
    assert_eq!((r.status.as_str(), r.judge_token), ("WR", None));
    assert_eq!(r.judge_attempts, 1);

    let job = acquired(db.acquire().await.unwrap());
    let o = finish(&db, &job.lease, Err(JudgeError::Fatal("y".into()))).await;
    assert_eq!(o, JobOutcome::InternalError("y".into()));
    let r = row(&t, retry).await;
    assert_eq!((r.status.as_str(), r.judge_token), ("IE", None));

    // lease を失っていれば何も書かない（Retry でも Fatal でも）。
    let s = t.insert_submission(p, "WJ", 10).await;
    let job = acquired(db.acquire().await.unwrap());
    t.exec(&format!(
        "UPDATE submissions SET status = 'WR', judge_token = NULL, lease_until = NULL WHERE id = {s}"
    ))
    .await;
    for e in [JudgeError::Retry("z".into()), JudgeError::Fatal("z".into())] {
        finish(&db, &job.lease, Err(e)).await;
        assert_eq!(row(&t, s).await.status, "WR");
    }
    assert_eq!(
        finish(&db, &job.lease, Err(JudgeError::LostLease)).await,
        JobOutcome::LostLease
    );
    t.drop_db().await;
}
