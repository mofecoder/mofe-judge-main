//! ジョブの確保・延長・解放（MOFE_TEST_DB_URL が無ければ飛ばす）。

mod common;

use common::TestDb;
use mofe_judge_worker::db::{
    AcquireOutcome, DEFAULT_CHECKER_PATH, DbError, Job, NewTestcaseResult, Verdict,
};

macro_rules! test_db {
    () => {
        match TestDb::create().await {
            Some(t) => t,
            None => return,
        }
    };
}

fn acquired(o: AcquireOutcome) -> Job {
    match o {
        AcquireOutcome::Acquired(j) => j,
        other => panic!("確保できなかった: {other:?}"),
    }
}

fn row(
    testcase_id: i64,
    status: &str,
    score: Option<i64>,
    execution_time: i32,
    execution_memory: i32,
) -> NewTestcaseResult<'_> {
    NewTestcaseResult {
        testcase_id,
        status,
        score,
        execution_time,
        execution_memory,
        outputs: None,
    }
}

#[tokio::test]
async fn concurrent_workers_get_distinct_jobs() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let only = t.insert_submission(p, "WJ", 10).await;

    // 1件を2つの worker が同時に取りにいく。
    let (a, b) = (t.db("w-a"), t.db("w-b"));
    let (ra, rb) = tokio::join!(a.acquire(), b.acquire());
    let outcomes = [ra.unwrap(), rb.unwrap()];
    let got: Vec<_> = outcomes
        .iter()
        .filter_map(|o| match o {
            AcquireOutcome::Acquired(j) => Some(j.lease.id),
            _ => None,
        })
        .collect();
    assert_eq!(got, vec![only]);
    assert!(outcomes.contains(&AcquireOutcome::Empty));

    // WJ と WR を 30 件ずつ、24 の worker が Empty になるまで取り続ける。
    // どれも1回だけ取られ、ロックの競合（1213 / 1205）は Err にならない。
    let mut ids = Vec::new();
    for i in 0..60 {
        let status = if i % 2 == 0 { "WJ" } else { "WR" };
        ids.push(t.insert_submission(p, status, 1000 - i).await);
    }
    let mut set = tokio::task::JoinSet::new();
    for i in 0..24 {
        let db = t.db(&format!("w{i}"));
        set.spawn(async move {
            let mut got = Vec::new();
            loop {
                match db.acquire().await.unwrap() {
                    AcquireOutcome::Acquired(j) => got.push(j.lease.id),
                    AcquireOutcome::Empty => return got,
                    other => panic!("{other:?}"),
                }
            }
        });
    }
    let mut got: Vec<i64> = set.join_all().await.into_iter().flatten().collect();
    // 競合で Empty を返した worker がいても、残りは1つの worker で取りきれる。
    let db = t.db("w-last");
    while let AcquireOutcome::Acquired(j) = db.acquire().await.unwrap() {
        got.push(j.lease.id);
    }
    got.sort();
    ids.sort();
    assert_eq!(got, ids);
    t.drop_db().await;
}

#[tokio::test]
async fn acquire_sets_lease_and_reads_columns() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let s = t.insert_submission(p, "WJ", 1).await;
    let job = acquired(t.db("w1").acquire().await.unwrap());
    assert_eq!(job.lease.id, s);
    assert_eq!(job.problem_id, p);
    assert_eq!(job.user_id, 1);
    assert_eq!(job.path, "src/x.cpp");
    assert_eq!(job.lang, "cpp23");
    assert_eq!(job.judge_attempts, 1);
    assert_eq!(job.lease.requeue_status, "WJ");
    assert_eq!(job.lease.token.as_str().len(), 26);

    let row = t.submission(s).await;
    assert_eq!(row.judge_token.as_deref(), Some(job.lease.token.as_str()));
    assert_eq!(row.judge_worker.as_deref(), Some("w1"));
    assert_eq!(row.leased, Some(1));
    assert_eq!(t.db("w2").acquire().await.unwrap(), AcquireOutcome::Empty);
    t.drop_db().await;
}

#[tokio::test]
async fn wj_before_wr() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let wr = t.insert_submission(p, "WR", 100).await; // より古い
    let wj = t.insert_submission(p, "WJ", 1).await;
    let db = t.db("w");
    let first = acquired(db.acquire().await.unwrap());
    let second = acquired(db.acquire().await.unwrap());
    assert_eq!(first.lease.id, wj);
    assert_eq!(second.lease.id, wr);
    assert_eq!(second.lease.requeue_status, "WR");
    t.drop_db().await;
}

/// WJ を取る UPDATE は index `[status, updated_at]` の WJ の範囲だけを読むので、
/// 別のトランザクションが WR の行をロックしていても待たない。
#[tokio::test]
async fn taking_wj_does_not_wait_for_locked_wr() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let wr = t.insert_submission(p, "WR", 100).await;
    let wj = t.insert_submission(p, "WJ", 1).await;
    let mut tx = t.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM submissions WHERE id = ? FOR UPDATE")
        .bind(wr)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let got = tokio::time::timeout(std::time::Duration::from_secs(10), t.db("w").acquire())
        .await
        .expect("WR の行のロックを待った");
    assert_eq!(acquired(got.unwrap()).lease.id, wj);
    tx.rollback().await.unwrap();
    t.drop_db().await;
}

#[tokio::test]
async fn reclaims_expired_lease() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let s = t.insert_submission(p, "WJ", 1).await;
    let first = acquired(t.db("w1").acquire().await.unwrap());
    t.db("w1")
        .set_status(&first.lease, &Verdict::status("WIP"))
        .await
        .unwrap();

    // lease が残っているうちは取れない。
    assert_eq!(t.db("w2").acquire().await.unwrap(), AcquireOutcome::Empty);

    t.exec("UPDATE submissions SET lease_until = NOW(6) - INTERVAL 1 SECOND")
        .await;
    let second = acquired(t.db("w2").acquire().await.unwrap());
    assert_eq!(second.lease.id, s);
    assert_eq!(second.judge_attempts, 2);
    assert_ne!(second.lease.token, first.lease.token);
    assert_eq!(second.lease.requeue_status, "WJ");
    assert_eq!(t.submission(s).await.judge_worker.as_deref(), Some("w2"));

    // 古い worker の lease は失われている。
    assert!(matches!(
        t.db("w1").extend(&first.lease).await,
        Err(DbError::LostLease)
    ));
    t.drop_db().await;
}

#[tokio::test]
async fn rejudge_loses_lease() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let s = t.insert_submission(p, "WJ", 1).await;
    let db = t.db("w");
    let job = acquired(db.acquire().await.unwrap());
    db.extend(&job.lease).await.unwrap();
    db.insert_testcase_result(&job.lease, &row(1, "AC", Some(100), 10, 1024))
        .await
        .unwrap();
    assert_eq!(t.count_results(s).await, 1);

    // backend のリジャッジ（S5）と同じ更新。
    t.exec(
        "UPDATE submissions SET status = 'WR', judge_token = NULL, lease_until = NULL,
           judge_attempts = 0",
    )
    .await;

    assert!(matches!(
        db.extend(&job.lease).await,
        Err(DbError::LostLease)
    ));
    assert!(matches!(
        db.set_status(&job.lease, &Verdict::status("WIP")).await,
        Err(DbError::LostLease)
    ));
    assert!(matches!(
        db.release(&job.lease, &Verdict::status("AC")).await,
        Err(DbError::LostLease)
    ));
    assert!(matches!(
        db.abandon(&job.lease).await,
        Err(DbError::LostLease)
    ));
    // INSERT はロールバックされる。
    assert!(matches!(
        db.insert_testcase_result(&job.lease, &row(2, "WA", None, 10, 1024))
            .await,
        Err(DbError::LostLease)
    ));
    assert_eq!(t.count_results(s).await, 1);
    assert_eq!(t.submission(s).await.status, "WR");
    t.drop_db().await;
}

#[tokio::test]
async fn release_writes_result_and_clears_lease() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let s = t.insert_submission(p, "WJ", 1).await;
    let db = t.db("w");
    let job = acquired(db.acquire().await.unwrap());
    db.set_status(&job.lease, &Verdict::status("CP"))
        .await
        .unwrap();
    // 同じ値の UPDATE でも 0 行にならない（CLIENT_FOUND_ROWS）。
    db.set_status(&job.lease, &Verdict::status("CP"))
        .await
        .unwrap();
    let v = Verdict {
        status: "AC".into(),
        point: Some(100),
        execution_time: Some(12),
        execution_memory: Some(3456),
        compile_error: None,
    };
    db.release(&job.lease, &v).await.unwrap();
    let row = t.submission(s).await;
    assert_eq!(row.status, "AC");
    assert_eq!(row.judge_token, None);
    assert_eq!(row.leased, Some(0));
    assert!(matches!(
        db.extend(&job.lease).await,
        Err(DbError::LostLease)
    ));
    assert_eq!(db.acquire().await.unwrap(), AcquireOutcome::Empty);
    t.drop_db().await;
}

#[tokio::test]
async fn abandon_requeues_and_keeps_counting() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let s = t.insert_submission(p, "WR", 1).await;
    let db = t.db("w");
    for attempt in 1..=3 {
        let job = acquired(db.acquire().await.unwrap());
        assert_eq!(job.judge_attempts, attempt);
        db.set_status(&job.lease, &Verdict::status("WIP"))
            .await
            .unwrap();
        db.abandon(&job.lease).await.unwrap();
        let row = t.submission(s).await;
        assert_eq!(row.status, "WR");
        assert_eq!(row.judge_token, None);
    }
    // 4回目は上限を超えるので IE。
    assert_eq!(
        db.acquire().await.unwrap(),
        AcquireOutcome::GaveUp {
            submission_id: s,
            problem_id: p,
            attempts: 4
        }
    );
    let row = t.submission(s).await;
    assert_eq!(row.status, "IE");
    assert_eq!(row.judge_token, None);
    t.drop_db().await;
}

#[tokio::test]
async fn gives_up_after_max_attempts_on_reclaim() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let s = t.insert_submission(p, "WJ", 1).await;
    for _ in 1..=3 {
        acquired(t.db("w").acquire().await.unwrap());
        t.exec("UPDATE submissions SET lease_until = NOW(6) - INTERVAL 1 SECOND")
            .await;
    }
    assert_eq!(
        t.db("w").acquire().await.unwrap(),
        AcquireOutcome::GaveUp {
            submission_id: s,
            problem_id: p,
            attempts: 4
        }
    );
    let row = t.submission(s).await;
    assert_eq!((row.status.as_str(), row.judge_attempts), ("IE", 4));
    assert_eq!(t.db("w").acquire().await.unwrap(), AcquireOutcome::Empty);
    t.drop_db().await;
}

#[tokio::test]
async fn skips_deleted_submissions() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let s = t.insert_submission(p, "WJ", 1).await;
    t.exec("UPDATE submissions SET deleted_at = NOW(6)").await;
    assert_eq!(t.db("w").acquire().await.unwrap(), AcquireOutcome::Empty);

    // 判定中に削除されたら lease を失う。
    t.exec("UPDATE submissions SET deleted_at = NULL").await;
    let job = acquired(t.db("w").acquire().await.unwrap());
    t.exec("UPDATE submissions SET deleted_at = NOW(6)").await;
    assert!(matches!(
        t.db("w").extend(&job.lease).await,
        Err(DbError::LostLease)
    ));
    // lease が切れても回収しない。
    t.exec("UPDATE submissions SET lease_until = NOW(6) - INTERVAL 1 SECOND")
        .await;
    assert_eq!(t.db("w").acquire().await.unwrap(), AcquireOutcome::Empty);
    assert_eq!(t.submission(s).await.judge_attempts, 1);
    t.drop_db().await;
}

#[tokio::test]
async fn acquire_clears_previous_results() {
    let t = test_db!();
    let p = t.insert_problem("u", None).await;
    let s = t.insert_submission(p, "WJ", 1).await;
    let other = t.insert_submission(p, "AC", 1).await;
    let db = t.db("w");
    let job = acquired(db.acquire().await.unwrap());
    for tc in 1..=3 {
        db.insert_testcase_result(&job.lease, &row(tc, "AC", None, 1, 1))
            .await
            .unwrap();
    }
    t.exec(&format!(
        "INSERT INTO testcase_results (submission_id, testcase_id, status, execution_time,
           execution_memory, created_at, updated_at) VALUES ({other}, 1, 'AC', 1, 1, NOW(6), NOW(6))"
    ))
    .await;
    t.exec("UPDATE submissions SET lease_until = NOW(6) - INTERVAL 1 SECOND")
        .await;
    acquired(db.acquire().await.unwrap());
    assert_eq!(t.count_results(s).await, 0);
    assert_eq!(t.count_results(other).await, 1);
    t.drop_db().await;
}

#[tokio::test]
async fn reads_problem_and_testcases() {
    let t = test_db!();
    let p1 = t.insert_problem("uuid-1", None).await;
    let p2 = t
        .insert_problem("uuid-2", Some("checker_sources/custom.cpp"))
        .await;
    for (name, deleted) in [("b.txt", false), ("a.txt", false), ("gone.txt", true)] {
        t.exec(&format!(
            "INSERT INTO testcases (problem_id, name, created_at, updated_at, deleted_at)
             VALUES ({p1}, '{name}', NOW(6), NOW(6), {})",
            if deleted { "NOW(6)" } else { "NULL" }
        ))
        .await;
    }
    let db = t.db("w");
    let problem = db.problem(p1).await.unwrap();
    assert_eq!(problem.uuid, "uuid-1");
    assert_eq!(problem.execution_time_limit, 1500);
    assert_eq!(problem.checker_path, DEFAULT_CHECKER_PATH);
    assert_eq!(
        db.problem(p2).await.unwrap().checker_path,
        "checker_sources/custom.cpp"
    );
    let names: Vec<_> = db
        .testcases(p1)
        .await
        .unwrap()
        .into_iter()
        .map(|tc| tc.name)
        .collect();
    assert_eq!(names, ["b.txt", "a.txt"]);
    t.drop_db().await;
}

/// 旧ジャッジと並べて動かす（S8b）: `legacy_judge` の worker は旧ジャッジの言語（active な言語の
/// alias）の WJ / WR を取らない。旧言語（`cpp17_gcc10`）と新しい key は取る。そうでない worker は全部取る。
#[tokio::test]
async fn legacy_judge_skips_legacy_langs() {
    let t = test_db!();
    let languages = mofe_judge_worker::lang::LanguagesFile::load_checked(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("languages.toml"),
    )
    .unwrap();
    let p = t.insert_problem("u", None).await;
    let mut ids = Vec::new();
    for (lang, status, age) in [
        ("cpp23_gcc:12.2.0", "WJ", 500),
        ("cpp23", "WJ", 400),
        ("cpp17_gcc10", "WJ", 300),
        ("python:3.12.4", "WR", 600),
        ("python", "WR", 200),
    ] {
        let id = t.insert_submission(p, status, age).await;
        t.exec(&format!(
            "UPDATE submissions SET lang = '{lang}' WHERE id = {id}"
        ))
        .await;
        ids.push(id);
    }
    let [old_cpp, cpp23, cpp17, old_py_wr, py_wr] = ids[..] else {
        unreachable!()
    };

    let new = t.db("new").excluding_langs(languages.legacy_langs());
    assert!(new.excluded_langs().contains("cpp23_gcc:12.2.0"));
    let mut got = Vec::new();
    loop {
        match new.acquire().await.unwrap() {
            AcquireOutcome::Acquired(j) => got.push((j.lease.id, j.lang)),
            AcquireOutcome::Empty => break,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        got,
        vec![
            (cpp23, "cpp23".to_string()),
            (cpp17, "cpp17_gcc10".to_string()),
            (py_wr, "python".to_string()),
        ]
    );
    for id in [old_cpp, old_py_wr] {
        let r = t.submission(id).await;
        assert_eq!((r.judge_token, r.judge_attempts), (None, 0), "{id}");
    }

    // legacy_judge でない worker（既定）は旧ジャッジの言語も取る。
    let all = t.db("all");
    assert_eq!(all.excluded_langs(), "");
    assert_eq!(acquired(all.acquire().await.unwrap()).lease.id, old_cpp);
    assert_eq!(acquired(all.acquire().await.unwrap()).lease.id, old_py_wr);
    assert_eq!(all.acquire().await.unwrap(), AcquireOutcome::Empty);
    t.drop_db().await;
}
