//! TLE ノックアウト: TLE が出たら、部分点が得られなくなったケースを実行せずに終える。
//!
//! 提出ごとに選ぶ（`submissions.tle_knockout`）。問題の設定（`problems.tle_knockout`）が
//! NULL なら、集計が「通常」の testcase_set だけの問題で有効（合計・最大・最小があれば無効）。
//!
//! 最初の TLE までは全部実行する。TLE の後は、ケースを含む集合のうち
//! 「集合 ⊆ AC のケース ∪ 実行していないケース」のものが1つでもあれば実行し、無ければ飛ばす。
//! 飛ばしたケースの testcase_results は書かない（採点では結果の無いケースとして扱う）。
//! 点が 0 の集合（サンプルなど）も、条件を満たせば実行する（ユーザーの決定）。
//!
//! 飛ばしたケースを含む集合は、飛ばした時点ですでに条件を満たさない（条件は実行するほど
//! 崩れる一方）ので、条件は「AC 以外の結果が出たケースを含まない」と同じになる。

use std::collections::HashMap;

use super::scoring::{AggregateType, TestcaseSet};
use super::status::JudgeStatus;

/// 提出でノックアウトを使うか。`requested` は提出の列、`problem` は問題の列（NULL はデフォルト）。
pub fn enabled(requested: bool, problem: Option<bool>, sets: &[TestcaseSet]) -> bool {
    requested && problem.unwrap_or_else(|| default_for(sets))
}

/// 問題の列が NULL のときのデフォルト。集計が合計・最大・最小の集合があると、飛ばしたケースの点が
/// 失われることがあるので無効にする。
pub fn default_for(sets: &[TestcaseSet]) -> bool {
    sets.iter().all(|s| s.aggregate == AggregateType::None)
}

/// ジャッジ中のノックアウトの状態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Knockout {
    /// テストケース → それを含む集合の番号
    sets_of: HashMap<i64, Vec<usize>>,
    /// AC 以外の結果が出たケースを含む集合
    dead: Vec<bool>,
    /// TLE が出たか
    triggered: bool,
}

impl Knockout {
    pub fn new(sets: &[TestcaseSet]) -> Self {
        let mut sets_of: HashMap<i64, Vec<usize>> = HashMap::new();
        for (i, s) in sets.iter().enumerate() {
            for &id in &s.testcase_ids {
                sets_of.entry(id).or_default().push(i);
            }
        }
        Self {
            sets_of,
            dead: vec![false; sets.len()],
            triggered: false,
        }
    }

    /// このケースを実行するか。TLE の前は常に実行する。
    pub fn should_run(&self, testcase_id: i64) -> bool {
        !self.triggered
            || self
                .sets_of
                .get(&testcase_id)
                .is_some_and(|sets| sets.iter().any(|&i| !self.dead[i]))
    }

    /// 実行したケースの結果を記録する。
    pub fn record(&mut self, testcase_id: i64, status: JudgeStatus) {
        if status != JudgeStatus::AC {
            for &i in self.sets_of.get(&testcase_id).into_iter().flatten() {
                self.dead[i] = true;
            }
        }
        if status == JudgeStatus::TLE {
            self.triggered = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use JudgeStatus::*;

    fn set(aggregate: AggregateType, points: i64, ids: &[i64]) -> TestcaseSet {
        TestcaseSet {
            id: 0,
            points,
            aggregate,
            testcase_ids: ids.to_vec(),
        }
    }

    /// ケースを id 順に流し、実行したケースを返す。`status` は各ケースの結果。
    fn run(sets: &[TestcaseSet], ids: &[i64], status: impl Fn(i64) -> JudgeStatus) -> Vec<i64> {
        let mut k = Knockout::new(sets);
        let mut ran = Vec::new();
        for &id in ids {
            if k.should_run(id) {
                k.record(id, status(id));
                ran.push(id);
            }
        }
        ran
    }

    #[test]
    fn enabled_by_submission_and_problem() {
        let none = [set(AggregateType::None, 100, &[1])];
        let sum = [
            set(AggregateType::None, 0, &[1]),
            set(AggregateType::Sum, 0, &[1]),
        ];
        assert!(enabled(true, None, &none));
        assert!(!enabled(false, None, &none));
        assert!(!enabled(true, Some(false), &none));
        // 合計・最大・最小があればデフォルトは無効。問題で有効にすれば使う。
        assert!(!enabled(true, None, &sum));
        assert!(enabled(true, Some(true), &sum));
        assert!(!enabled(false, Some(true), &sum));
        for agg in [AggregateType::Max, AggregateType::Min] {
            assert!(!default_for(&[set(agg, 0, &[1])]));
        }
        // 集合が無ければ有効（どのケースも点に関係しない）。
        assert!(default_for(&[]));
    }

    #[test]
    fn runs_everything_without_tle() {
        let sets = [set(AggregateType::None, 100, &[1, 2, 3])];
        let ran = run(&sets, &[1, 2, 3], |id| if id == 1 { WA } else { AC });
        assert_eq!(ran, [1, 2, 3]);
    }

    /// TLE の後は、まだ点が得られる集合のケースだけを実行する。
    #[test]
    fn keeps_running_sets_that_can_still_score() {
        let sets = [
            set(AggregateType::None, 0, &[1]),                 // sample
            set(AggregateType::None, 20, &[1, 3, 4]),          // 3 が WA で失う
            set(AggregateType::None, 30, &[1, 5]),             // 得られる
            set(AggregateType::None, 50, &[1, 2, 3, 4, 5, 6]), // 2 の TLE で失う
        ];
        let status = |id| match id {
            2 => TLE,
            3 => WA,
            _ => AC,
        };
        assert_eq!(run(&sets, &[1, 2, 3, 4, 5, 6], status), [1, 2, 3, 5]);
    }

    /// TLE の前の WA で失った集合のケースは、TLE の後に実行しない。
    #[test]
    fn failures_before_tle_count() {
        let sets = [
            set(AggregateType::None, 50, &[1, 3]),
            set(AggregateType::None, 50, &[2, 4]),
        ];
        let status = |id| match id {
            1 => WA,
            2 => TLE,
            _ => AC,
        };
        assert_eq!(run(&sets, &[1, 2, 3, 4], status), [1, 2]);
        // TLE の前なら失った集合のケースも実行する。
        let status = |id| match id {
            1 => WA,
            4 => TLE,
            _ => AC,
        };
        assert_eq!(run(&sets, &[1, 2, 3, 4], status), [1, 2, 3, 4]);
    }

    /// どの集合にも属さないケースは TLE の後に実行しない。点が 0 の集合は実行する。
    #[test]
    fn unassigned_cases_are_skipped_and_zero_point_sets_run() {
        let sets = [
            set(AggregateType::None, 100, &[1, 2]),
            set(AggregateType::None, 0, &[4]),
        ];
        let status = |id| if id == 1 { TLE } else { AC };
        assert_eq!(run(&sets, &[1, 2, 3, 4], status), [1, 4]);
    }

    /// TLE の後の TLE も、AC 以外の結果として集合を失わせる。
    #[test]
    fn later_tle_kills_its_sets() {
        let sets = [
            set(AggregateType::None, 10, &[1]),
            set(AggregateType::None, 10, &[2, 3]),
            set(AggregateType::None, 10, &[4]),
        ];
        let status = |id| if id <= 2 { TLE } else { AC };
        assert_eq!(run(&sets, &[1, 2, 3, 4], status), [1, 2, 4]);
    }

    /// 合計・最大・最小の集合も同じ規則（問題で有効にしたとき）。
    #[test]
    fn same_rule_for_custom_scores() {
        let sets = [set(AggregateType::Sum, 0, &[1, 2, 3])];
        let status = |id| if id == 1 { TLE } else { AC };
        assert_eq!(run(&sets, &[1, 2, 3], status), [1]);
    }
}
