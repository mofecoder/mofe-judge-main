//! 判定で使う読み取りと judge_workers（MOFE_TEST_DB_URL が無ければ飛ばす）。

mod common;

use common::TestDb;
use mofe_judge_worker::config::GcsConfig;
use mofe_judge_worker::db::{
    AcquireOutcome, CodeTestJob, DbError, Job, ShadowSubmission, ShadowTestcaseResult,
    SubmissionJob, WorkerInfo,
};
use mofe_judge_worker::judge::capture::{Captured, Stream};
use mofe_judge_worker::judge::code_test::{
    CodeTestReporter, CodeTestResult, CodeTestStatus, Output,
};
use mofe_judge_worker::judge::job::{
    COMPILE_ERROR_MAX, CodeTestDbReporter, Reporter, Stage, SubmissionReporter,
};
use mofe_judge_worker::judge::method::{Case, CaseResult};
use mofe_judge_worker::judge::pipeline::{JobOutcome, finish};
use mofe_judge_worker::judge::runner::JudgeError;
use mofe_judge_worker::judge::scoring::{AggregateType, TestcaseSet};
use mofe_judge_worker::judge::status::JudgeStatus;
use mofe_judge_worker::storage::{Gcs, OutputStore};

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

fn acquired(o: AcquireOutcome) -> SubmissionJob {
    match o {
        AcquireOutcome::Acquired(Job::Submission(j)) => j,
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
    let mut rep = SubmissionReporter::new(&db, &job.lease, sets, None);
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
    rep.testcase(&case(1), &r1, &[]).await.unwrap();
    rep.testcase(&case(2), &r2, &[]).await.unwrap();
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
    let mut rep = SubmissionReporter::new(&db, &job.lease, vec![], None);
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

    // lease を失っていれば何も書かず LostLease（Retry でも Fatal でも。IE の通知もしない）。
    let s = t.insert_submission(p, "WJ", 10).await;
    let job = acquired(db.acquire().await.unwrap());
    t.exec(&format!(
        "UPDATE submissions SET status = 'WR', judge_token = NULL, lease_until = NULL WHERE id = {s}"
    ))
    .await;
    for e in [JudgeError::Retry("z".into()), JudgeError::Fatal("z".into())] {
        assert_eq!(finish(&db, &job.lease, Err(e)).await, JobOutcome::LostLease);
        assert_eq!(row(&t, s).await.status, "WR");
    }
    assert_eq!(
        finish(&db, &job.lease, Err(JudgeError::LostLease)).await,
        JobOutcome::LostLease
    );
    t.drop_db().await;
}

// ---- コードテスト（S10） ----

fn code_test(o: AcquireOutcome) -> CodeTestJob {
    match o {
        AcquireOutcome::Acquired(Job::CodeTest(j)) => j,
        other => panic!("コードテストを確保できなかった: {other:?}"),
    }
}

#[tokio::test]
async fn code_test_reporter_writes_stages_and_result() {
    let t = test_db!();
    let c = t.insert_code_test("WJ", 1, None).await;
    let db = t.db("w");
    let job = code_test(db.acquire().await.unwrap());
    let mut rep = CodeTestDbReporter::new(&db, &job.lease);
    rep.stage(Stage::Compiling).await.unwrap();
    assert_eq!(t.code_test(c).await.status, "CP");
    rep.stage(Stage::Running).await.unwrap();
    assert_eq!(t.code_test(c).await.status, "WIP");
    rep.finish(&CodeTestResult {
        status: CodeTestStatus::OK,
        stdout: Output {
            text: "3 😀\n".into(),
            size: Some(7),
        },
        stderr: Output {
            text: String::new(),
            size: None,
        },
        exit_code: Some(0),
        time_ms: 15,
        memory_kb: 2048,
    })
    .await
    .unwrap();
    let r = t.code_test(c).await;
    assert_eq!(r.status, "OK");
    // code_tests は utf8mb4 なので絵文字はそのまま。
    assert_eq!(r.standard_out.as_deref(), Some("3 😀\n"));
    assert_eq!(r.standard_error.as_deref(), Some(""));
    assert_eq!((r.stdout_size, r.stderr_size), (Some(7), None));
    assert_eq!(r.exit_code, Some(0));
    assert_eq!(
        (r.execution_time, r.execution_memory),
        (Some(15), Some(2048))
    );
    assert_eq!(r.compile_error, None);
    assert_eq!(r.judge_token, None);
    t.drop_db().await;
}

#[tokio::test]
async fn code_test_compile_error_and_fatal() {
    let t = test_db!();
    let c = t.insert_code_test("WJ", 2, None).await;
    let fatal = t.insert_code_test("WJ", 1, None).await;
    let db = t.db("w");
    let job = code_test(db.acquire().await.unwrap());
    assert_eq!(job.lease.id, c);
    let long = format!("error: 😀 {}", "x".repeat(70_000));
    CodeTestDbReporter::new(&db, &job.lease)
        .compile_error(&long)
        .await
        .unwrap();
    let r = t.code_test(c).await;
    assert_eq!(r.status, "CE");
    let ce = r.compile_error.unwrap();
    assert!(ce.starts_with("error: 😀 xxx"));
    assert_eq!(ce.len(), COMPILE_ERROR_MAX);
    assert_eq!(
        (r.standard_out, r.exit_code, r.execution_time),
        (None, None, None)
    );

    // Fatal（言語が無いなど）は status だけ IE。
    let job = code_test(db.acquire().await.unwrap());
    assert_eq!(job.lease.id, fatal);
    let o = finish(&db, &job.lease, Err(JudgeError::Fatal("y".into()))).await;
    assert_eq!(o, JobOutcome::InternalError("y".into()));
    let r = t.code_test(fatal).await;
    assert_eq!((r.status.as_str(), r.judge_token), ("IE", None));
    t.drop_db().await;
}

#[derive(Debug, sqlx::FromRow)]
struct WorkerRow {
    hostname: String,
    image_tag: String,
    cpu_model: Option<String>,
    slots: i32,
    bench_ms: Option<i32>,
    accepting: i8,
    fresh: i64,
}

async fn worker_row(t: &TestDb, id: &str) -> WorkerRow {
    sqlx::query_as(
        "SELECT hostname, image_tag, cpu_model, slots, bench_ms, accepting,
                heartbeat_at > NOW(6) - INTERVAL 5 SECOND AS fresh
         FROM judge_workers WHERE id = ?",
    )
    .bind(id)
    .fetch_one(&t.pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn register_heartbeat_and_bench() {
    let t = test_db!();
    let db = t.db("judge-1-abc");
    let info = WorkerInfo {
        hostname: "judge-1".into(),
        image_tag: "2611".into(),
        cpu_model: Some("AMD EPYC".into()),
        slots: 3,
    };
    // 行が無ければ heartbeat は Data（登録し直す合図）。
    assert!(matches!(db.heartbeat().await, Err(DbError::Data(_))));
    db.register_worker(&info).await.unwrap();
    db.set_bench_ms(321).await.unwrap();
    let r = worker_row(&t, "judge-1-abc").await;
    assert_eq!(
        (r.hostname.as_str(), r.image_tag.as_str()),
        ("judge-1", "2611")
    );
    assert_eq!(r.cpu_model.as_deref(), Some("AMD EPYC"));
    assert_eq!(
        (r.slots, r.bench_ms, r.accepting, r.fresh),
        (3, Some(321), 1, 1)
    );
    assert!(db.heartbeat().await.unwrap());

    // 手で accepting を切ると heartbeat が false を返す。登録し直しても accepting は残す。
    t.exec("UPDATE judge_workers SET accepting = 0, heartbeat_at = NOW(6) - INTERVAL 1 HOUR")
        .await;
    assert!(!db.heartbeat().await.unwrap());
    assert_eq!(worker_row(&t, "judge-1-abc").await.fresh, 1);
    db.register_worker(&WorkerInfo {
        image_tag: "2612".into(),
        ..info
    })
    .await
    .unwrap();
    let r = worker_row(&t, "judge-1-abc").await;
    assert_eq!(
        (r.image_tag.as_str(), r.accepting, r.bench_ms),
        ("2612", 0, None)
    );
    t.drop_db().await;
}

/// 確保した提出の output_capture（S7b）と tle_knockout を読む。
#[tokio::test]
async fn acquire_reads_output_capture() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let plain = t.insert_submission(p, "WJ", 20).await;
    let debug = t.insert_submission(p, "WJ", 10).await;
    t.exec(&format!(
        "UPDATE submissions SET output_capture = 'all', tle_knockout = TRUE WHERE id = {debug}"
    ))
    .await;
    let db = t.db("w");
    let a = acquired(db.acquire().await.unwrap());
    let b = acquired(db.acquire().await.unwrap());
    assert_eq!(
        (a.lease.id, a.output_capture, a.tle_knockout),
        (plain, None, false)
    );
    assert_eq!(
        (b.lease.id, b.output_capture.as_deref(), b.tle_knockout),
        (debug, Some("all"), true)
    );
    t.drop_db().await;
}

/// fake-gcs にバケットを作る。
async fn create_bucket(endpoint: &str) -> String {
    let bucket = format!("o-{}", ulid::Ulid::generate().to_string().to_lowercase());
    let r = reqwest::Client::new()
        .post(format!("{endpoint}/storage/v1/b"))
        .json(&serde_json::json!({ "name": bucket }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    bucket
}

async fn outputs_of(t: &TestDb, submission_id: i64) -> Vec<(i64, Option<String>)> {
    sqlx::query_as(
        "SELECT testcase_id, outputs FROM testcase_results WHERE submission_id = ? ORDER BY testcase_id",
    )
    .bind(submission_id)
    .fetch_all(&t.pool)
    .await
    .unwrap()
}

/// 出力を保存してから、outputs の JSON 付きで INSERT する。保存できなかったストリームは
/// error を書いて続ける。lease を失っていれば INSERT しない（S7b）。
#[tokio::test]
async fn submission_reporter_saves_outputs() {
    let t = test_db!();
    let Some(endpoint) = common::env_or_skip("MOFE_TEST_GCS_ENDPOINT") else {
        t.drop_db().await;
        return;
    };
    let bucket = create_bucket(&endpoint).await;
    let config = |bucket: &str| GcsConfig {
        endpoint: endpoint.clone(),
        output_bucket: bucket.into(),
        ..Default::default()
    };
    let store = OutputStore::new(&config(&bucket)).await.unwrap().unwrap();
    let missing = OutputStore::new(&config("no-such-bucket"))
        .await
        .unwrap()
        .unwrap();

    let p = t.insert_problem("u", None).await;
    let s = t.insert_submission(p, "WJ", 10).await;
    let db = t.db("w");
    let job = acquired(db.acquire().await.unwrap());
    let token = job.lease.token.as_str().to_string();
    let r = CaseResult {
        status: JudgeStatus::WA,
        score: None,
        time_ms: 5,
        memory_kb: 100,
    };
    let outputs = [
        Captured {
            stream: Stream::UserStdout,
            data: Some("out\n".into()),
            size: Some(4),
            truncated: false,
        },
        Captured {
            stream: Stream::UserStderr,
            data: Some("xxxx".into()),
            size: None,
            truncated: true,
        },
        Captured::failed(Stream::CheckerStdout),
    ];

    let mut rep = SubmissionReporter::new(&db, &job.lease, vec![], Some(&store));
    rep.testcase(&case(1), &r, &outputs).await.unwrap();
    // 出力が無いケース（通常の提出と同じ）は NULL。
    rep.testcase(&case(2), &r, &[]).await.unwrap();
    let mut rep = SubmissionReporter::new(&db, &job.lease, vec![], Some(&missing));
    rep.testcase(&case(3), &r, &outputs[..1]).await.unwrap();

    let rows = outputs_of(&t, s).await;
    assert_eq!(rows.len(), 3);
    let meta: serde_json::Value = serde_json::from_str(rows[0].1.as_deref().unwrap()).unwrap();
    assert_eq!(
        meta,
        serde_json::json!({
            "prefix": format!("{s}/{token}/1/"),
            "streams": {
                "user_stdout": {"size": 4, "saved": 4, "truncated": false},
                "user_stderr": {"size": null, "saved": 4, "truncated": true},
                "checker_stdout": {"size": null, "saved": null, "truncated": false, "error": "capture"},
            }
        })
    );
    assert_eq!(rows[1], (2, None));
    let meta: serde_json::Value = serde_json::from_str(rows[2].1.as_deref().unwrap()).unwrap();
    assert_eq!(meta["streams"]["user_stdout"]["error"], "upload");
    assert_eq!(
        meta["streams"]["user_stdout"]["saved"],
        serde_json::Value::Null
    );

    let gcs = Gcs::new(&config(&bucket)).await.unwrap();
    let body = gcs
        .get(&bucket, &format!("{s}/{token}/1/user_stdout"), None)
        .await
        .unwrap();
    assert_eq!(&body[..], b"out\n");
    let body = gcs
        .get(&bucket, &format!("{s}/{token}/1/user_stderr"), None)
        .await
        .unwrap();
    assert_eq!(&body[..], b"xxxx");

    // リジャッジされたら（トークンが変わったら）INSERT しない。
    t.exec(&format!(
        "UPDATE submissions SET status = 'WR', judge_token = NULL, lease_until = NULL WHERE id = {s}"
    ))
    .await;
    let mut rep = SubmissionReporter::new(&db, &job.lease, vec![], Some(&store));
    let e = rep.testcase(&case(4), &r, &outputs).await.unwrap_err();
    assert!(matches!(e, JudgeError::LostLease), "{e:?}");
    assert_eq!(outputs_of(&t, s).await.len(), 3);
    t.drop_db().await;
}

/// 判定待ちの詰まり（S7c）: WJ でトークンが無く、削除されていないものだけを数える。
#[tokio::test]
async fn queue_snapshot_counts_waiting_wj_only() {
    let t = test_db!();
    let db = t.db("w");
    let empty = db.queue_snapshot().await.unwrap();
    assert_eq!((empty.waiting, empty.oldest_wait_secs), (0, None));

    let p = t.insert_problem("u", None).await;
    t.insert_submission(p, "WJ", 400).await;
    t.insert_submission(p, "WJ", 100).await;
    t.insert_submission(p, "WR", 1000).await; // リジャッジは数えない
    t.insert_submission(p, "CP", 1500).await;
    let judging = t.insert_submission(p, "WJ", 2000).await;
    let deleted = t.insert_submission(p, "WJ", 3000).await;
    t.exec(&format!(
        "UPDATE submissions SET judge_token = 'T', lease_until = NOW(6) WHERE id = {judging};
         UPDATE submissions SET deleted_at = NOW(6) WHERE id = {deleted}"
    ))
    .await;
    let q = db.queue_snapshot().await.unwrap();
    assert_eq!(q.waiting, 2);
    let oldest = q.oldest_wait_secs.unwrap();
    assert!((400..=405).contains(&oldest), "{oldest}");
    t.drop_db().await;
}

/// 旧ジャッジと並べて動かすとき（S8b）は、旧ジャッジの言語の判定待ちを数えない。
#[tokio::test]
async fn queue_snapshot_skips_excluded_langs() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let old = t.insert_submission(p, "WJ", 900).await;
    t.exec(&format!(
        "UPDATE submissions SET lang = 'cpp23_gcc:12.2.0' WHERE id = {old}"
    ))
    .await;
    t.insert_submission(p, "WJ", 300).await; // cpp23
    let all = t.db("w").queue_snapshot().await.unwrap();
    assert_eq!(all.waiting, 2);
    assert!(all.oldest_wait_secs.unwrap() >= 900);

    let q = t
        .db("w")
        .excluding_langs(["c17_gcc:12.2.0", "cpp23_gcc:12.2.0"])
        .queue_snapshot()
        .await
        .unwrap();
    assert_eq!(q.waiting, 1);
    let oldest = q.oldest_wait_secs.unwrap();
    assert!((300..=305).contains(&oldest), "{oldest}");
    t.drop_db().await;
}

/// 詰まりを確かめるのは、heartbeat が 90 秒以内の worker のうち id がいちばん小さいもの（S7c）。
#[tokio::test]
async fn queue_watcher_is_smallest_alive_worker() {
    let t = test_db!();
    let info = WorkerInfo {
        hostname: "h".into(),
        image_tag: "t".into(),
        cpu_model: None,
        slots: 1,
    };
    // 誰もいなければ誰でもない。
    assert!(!t.db("judge-b").is_queue_watcher().await.unwrap());
    for id in ["judge-a", "judge-b", "judge-c"] {
        t.db(id).register_worker(&info).await.unwrap();
    }
    assert!(t.db("judge-a").is_queue_watcher().await.unwrap());
    assert!(!t.db("judge-b").is_queue_watcher().await.unwrap());
    // judge-a が止まって 90 秒たつと judge-b が引き継ぐ。
    t.exec(
        "UPDATE judge_workers SET heartbeat_at = NOW(6) - INTERVAL 91 SECOND WHERE id = 'judge-a'",
    )
    .await;
    assert!(!t.db("judge-a").is_queue_watcher().await.unwrap());
    assert!(t.db("judge-b").is_queue_watcher().await.unwrap());
    assert!(!t.db("judge-c").is_queue_watcher().await.unwrap());
    t.drop_db().await;
}

/// IE の通知のリンクに使うコンテストの slug（S7c）。
#[tokio::test]
async fn contest_slug_of_problem() {
    let t = test_db!();
    let db = t.db("w");
    let free = t.insert_problem("u1", None).await;
    let in_contest = t.insert_problem("u2", None).await;
    t.exec(&format!(
        "INSERT INTO contests (id, slug, name, start_at, end_at, created_at, updated_at)
           VALUES (5, 'mofecon5', 'c', NOW(6), NOW(6), NOW(6), NOW(6));
         UPDATE problems SET contest_id = 5 WHERE id = {in_contest}"
    ))
    .await;
    assert_eq!(db.contest_slug_of_problem(free).await.unwrap(), None);
    assert_eq!(
        db.contest_slug_of_problem(in_contest)
            .await
            .unwrap()
            .as_deref(),
        Some("mofecon5")
    );
    assert_eq!(db.contest_slug_of_problem(9999).await.unwrap(), None);
    t.drop_db().await;
}

#[tokio::test]
async fn shadow_reads_submissions_and_results() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let a = t.insert_submission(p, "AC", 30).await;
    let deleted = t.insert_submission(p, "WA", 20).await;
    let b = t.insert_submission(p, "CE", 10).await;
    let c = t.insert_submission(p, "TLE", 5).await;
    t.exec(&format!(
        "UPDATE submissions SET point = 100, execution_time = 15, execution_memory = 3000 WHERE id = {a};
         UPDATE submissions SET deleted_at = NOW(6) WHERE id = {deleted};
         UPDATE submissions SET tle_knockout = TRUE WHERE id = {c};
         INSERT INTO testcase_results (submission_id, testcase_id, status, execution_time,
                                       execution_memory, created_at, updated_at, deleted_at) VALUES
           ({a}, 12, 'AC', 15, 3000, NOW(6), NOW(6), NULL),
           ({a}, 11, 'AC', 3, 2000, NOW(6), NOW(6), NULL),
           ({a}, 13, 'WA', 1, 1, NOW(6), NOW(6), NOW(6));"
    ))
    .await;
    let db = t.db("shadow");
    let subs = db.shadow_submissions(a, c, 1000).await.unwrap();
    let ids: Vec<i64> = subs.iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![a, b, c]);
    assert_eq!(
        subs[0],
        ShadowSubmission {
            id: a,
            problem_id: p,
            path: "src/x.cpp".into(),
            lang: "cpp23".into(),
            status: "AC".into(),
            point: Some(100),
            execution_time: Some(15),
            execution_memory: Some(3000),
            tle_knockout: false,
        }
    );
    assert_eq!(subs[1].point, None);
    assert!(subs[2].tle_knockout);
    // 範囲と件数の上限。
    let ids: Vec<i64> = db
        .shadow_submissions(b, c, 1)
        .await
        .unwrap()
        .iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids, vec![b]);

    let results = db.shadow_testcase_results(a).await.unwrap();
    assert_eq!(
        results,
        vec![
            ShadowTestcaseResult {
                testcase_id: 11,
                status: "AC".into(),
                execution_time: 3,
                execution_memory: 2000,
            },
            ShadowTestcaseResult {
                testcase_id: 12,
                status: "AC".into(),
                execution_time: 15,
                execution_memory: 3000,
            },
        ]
    );
    assert!(db.shadow_testcase_results(b).await.unwrap().is_empty());
    t.drop_db().await;
}
