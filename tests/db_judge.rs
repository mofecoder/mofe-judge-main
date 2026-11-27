//! 判定で使う読み取りと judge_workers（MOFE_TEST_DB_URL が無ければ飛ばす）。

mod common;

use common::TestDb;
use mofe_judge_worker::judge::scoring::{AggregateType, TestcaseSet};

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
