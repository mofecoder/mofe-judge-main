//! 採点（cafecoder-dev/cafecoder-docker-rs の `src/api/judge/scoring.rs` の移植）。
//!
//! テストケースの集合（testcase_sets）ごとに点を出し、合計する。
//! - None: 集合のケースがすべて AC なら `points`、そうでなければ 0。
//! - Sum / Max / Min: 各ケースの score（NULL は飛ばす）の合計・最大・最小。1つも無ければ 0。
//!   集計の結果が初期値（Sum・Max は 0、Min は i64::MAX）のままなら 0。

use std::collections::HashMap;

use super::status::JudgeStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggregateType {
    None,
    Sum,
    Max,
    Min,
}

impl AggregateType {
    /// testcase_sets.aggregate_type の値（0〜3）。
    pub fn from_db(v: i32) -> Option<Self> {
        Some(match v {
            0 => Self::None,
            1 => Self::Sum,
            2 => Self::Max,
            3 => Self::Min,
            _ => return None,
        })
    }

    fn identity(self) -> i64 {
        if self == Self::Min { i64::MAX } else { 0 }
    }

    fn update(self, total: i64, score: i64) -> i64 {
        match self {
            Self::None => 0,
            Self::Sum => total.saturating_add(score),
            Self::Max => total.max(score),
            Self::Min => total.min(score),
        }
    }
}

/// テストケースの集合（testcase_sets の1行と、属するテストケース）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestcaseSet {
    pub id: i64,
    pub points: i64,
    pub aggregate: AggregateType,
    pub testcase_ids: Vec<i64>,
}

/// テストケース1件の結果のうち、採点に使うもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaseScore {
    pub status: JudgeStatus,
    pub score: Option<i64>,
}

/// 集合1つの点。結果の無いケースは AC でなく、score も無いものとして扱う。
pub fn aggregate_testcase_set(set: &TestcaseSet, results: &HashMap<i64, CaseScore>) -> i64 {
    let agg = set.aggregate;
    if agg == AggregateType::None {
        let all_ac = set
            .testcase_ids
            .iter()
            .all(|id| results.get(id).is_some_and(|r| r.status == JudgeStatus::AC));
        return if all_ac { set.points } else { 0 };
    }
    let mut total = agg.identity();
    for id in &set.testcase_ids {
        if let Some(score) = results.get(id).and_then(|r| r.score) {
            total = agg.update(total, score);
        }
    }
    if total == agg.identity() { 0 } else { total }
}

/// 提出の点（集合ごとの点の合計）。CE と IE は呼ぶ側で 0 にする。
pub fn total_score(sets: &[TestcaseSet], results: &HashMap<i64, CaseScore>) -> i64 {
    sets.iter()
        .map(|s| aggregate_testcase_set(s, results))
        .fold(0i64, i64::saturating_add)
}

#[cfg(test)]
mod tests {
    use super::*;
    use JudgeStatus::*;

    fn set(aggregate: AggregateType, points: i64, ids: &[i64]) -> TestcaseSet {
        TestcaseSet {
            id: 1,
            points,
            aggregate,
            testcase_ids: ids.to_vec(),
        }
    }

    fn results(rs: &[(i64, JudgeStatus, Option<i64>)]) -> HashMap<i64, CaseScore> {
        rs.iter()
            .map(|&(id, status, score)| (id, CaseScore { status, score }))
            .collect()
    }

    #[test]
    fn from_db() {
        assert_eq!(AggregateType::from_db(0), Some(AggregateType::None));
        assert_eq!(AggregateType::from_db(1), Some(AggregateType::Sum));
        assert_eq!(AggregateType::from_db(2), Some(AggregateType::Max));
        assert_eq!(AggregateType::from_db(3), Some(AggregateType::Min));
        assert_eq!(AggregateType::from_db(4), None);
    }

    #[test]
    fn none_all_ac_gives_points() {
        let s = set(AggregateType::None, 100, &[1, 2]);
        let r = results(&[(1, AC, None), (2, AC, Some(5))]);
        assert_eq!(aggregate_testcase_set(&s, &r), 100);
        let r = results(&[(1, AC, None), (2, WA, None)]);
        assert_eq!(aggregate_testcase_set(&s, &r), 0);
        // 結果が無いケースは AC でない。
        let r = results(&[(1, AC, None)]);
        assert_eq!(aggregate_testcase_set(&s, &r), 0);
        // ケースの無い集合は旧ジャッジと同じく満点（すべて AC とみなす）。
        assert_eq!(
            aggregate_testcase_set(&set(AggregateType::None, 7, &[]), &r),
            7
        );
    }

    #[test]
    fn sum_ignores_status_and_null() {
        let s = set(AggregateType::Sum, 999, &[1, 2, 3]);
        let r = results(&[(1, WA, Some(30)), (2, AC, Some(100)), (3, IE, None)]);
        assert_eq!(aggregate_testcase_set(&s, &r), 130);
        // score が1つも無ければ 0（points は使わない）。
        let r = results(&[(1, AC, None)]);
        assert_eq!(aggregate_testcase_set(&s, &r), 0);
    }

    #[test]
    fn max() {
        let s = set(AggregateType::Max, 0, &[1, 2]);
        let r = results(&[(1, WA, Some(30)), (2, AC, Some(80))]);
        assert_eq!(aggregate_testcase_set(&s, &r), 80);
        // 負の点だけなら最大値は初期値 0 のまま → 0（旧ジャッジと同じ）。
        let r = results(&[(1, WA, Some(-3))]);
        assert_eq!(aggregate_testcase_set(&s, &r), 0);
    }

    /// TLE などの score は 0 なので、Min では 0 になる（旧ジャッジは NULL として飛ばしていた。
    /// decisions.md の「score と Min」）。
    #[test]
    fn min() {
        let s = set(AggregateType::Min, 0, &[1, 2, 3]);
        let r = results(&[(1, AC, Some(50)), (2, AC, Some(20)), (3, IE, None)]);
        assert_eq!(aggregate_testcase_set(&s, &r), 20);
        let r = results(&[(1, AC, Some(50)), (2, TLE, Some(0))]);
        assert_eq!(aggregate_testcase_set(&s, &r), 0);
        // 何も無ければ 0。
        assert_eq!(aggregate_testcase_set(&s, &results(&[])), 0);
    }

    #[test]
    fn total_is_sum_of_sets() {
        let sets = [
            set(AggregateType::None, 0, &[1]), // sample
            set(AggregateType::None, 100, &[1, 2, 3]),
            set(AggregateType::Sum, 0, &[4, 5]),
        ];
        let r = results(&[
            (1, AC, None),
            (2, AC, None),
            (3, AC, None),
            (4, WA, Some(30)),
            (5, AC, Some(100)),
        ]);
        assert_eq!(total_score(&sets, &r), 230);
        assert_eq!(total_score(&[], &r), 0);
    }
}
