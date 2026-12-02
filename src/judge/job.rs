//! ジョブの種類と結果の書き先（詳細設計 ②-8）。
//!
//! S7 は提出（submissions）だけ。S10 のコードテスト（code_tests）の書き先は `judge::code_test::CodeTestReporter`。

use std::collections::{BTreeMap, HashMap};

use super::capture::{
    Captured, ERROR_CAPTURE, ERROR_UPLOAD, OutputsMeta, StreamMeta, object_prefix,
};
use super::code_test::{CodeTestReporter, CodeTestResult, CodeTestStatus};
use super::method::{Case, CaseResult};
use super::runner::JudgeError;
use super::scoring::{CaseScore, TestcaseSet, total_score};
use super::status::JudgeStatus;
use crate::db::{CodeTestVerdict, Db, Lease, NewTestcaseResult, Verdict};
use crate::storage::OutputStore;

/// compile_error の上限（MySQL の TEXT は 65,535 バイト）。
pub const COMPILE_ERROR_MAX: usize = 65_535;

/// 判定の途中の段階。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// 準備とコンパイル（CP）
    Compiling,
    /// テストケースを実行中（WIP）
    Running,
}

/// 結果の書き先。どの書き込みも、lease を失っていれば [`JudgeError::LostLease`]。
#[allow(async_fn_in_trait)]
pub trait Reporter {
    /// 判定の段階（CP、WIP）。
    async fn stage(&mut self, stage: Stage) -> Result<(), JudgeError>;
    /// ケース1件の結果と、保存する出力（デバッグ提出のときだけ。S7b）。
    async fn testcase(
        &mut self,
        case: &Case,
        result: &CaseResult,
        outputs: &[Captured],
    ) -> Result<(), JudgeError>;
    /// 暫定結果（D1）。それまでで最も悪い結果が AC 以外になった・変わったときに呼ばれる。
    async fn provisional(&mut self, worst: JudgeStatus) -> Result<(), JudgeError>;
    /// コンパイルエラーで終わる（lease を手放す）。
    async fn compile_error(&mut self, message: &str) -> Result<(), JudgeError>;
    /// すべてのケースが終わった（採点して lease を手放す）。
    async fn finish(&mut self, results: &[(Case, CaseResult)]) -> Result<(), JudgeError>;
}

/// submissions と testcase_results に書く。出力は [`OutputStore`] に保存する。
pub struct SubmissionReporter<'a> {
    db: &'a Db,
    lease: &'a Lease,
    sets: Vec<TestcaseSet>,
    outputs: Option<&'a OutputStore>,
    /// 最終結果が IE で解放したときの理由（S7c の通知用）
    internal_error: Option<String>,
}

impl<'a> SubmissionReporter<'a> {
    pub fn new(
        db: &'a Db,
        lease: &'a Lease,
        sets: Vec<TestcaseSet>,
        outputs: Option<&'a OutputStore>,
    ) -> Self {
        Self {
            db,
            lease,
            sets,
            outputs,
            internal_error: None,
        }
    }

    /// 最終結果を IE で書いて解放したなら、その理由（どのテストケースが IE か）。
    pub fn internal_error(&self) -> Option<&str> {
        self.internal_error.as_deref()
    }

    /// 出力を保存し、`testcase_results.outputs` の JSON を返す。保存できなかったストリームは
    /// `error` を書いて続ける（判定には影響させない）。保存先が無いか、出力が無ければ None。
    async fn save_outputs(&self, testcase_id: i64, outputs: &[Captured]) -> Option<String> {
        if outputs.is_empty() {
            return None;
        }
        let Some(store) = self.outputs else {
            tracing::warn!("出力の保存先が無いのに出力を取り出した（保存しない）");
            return None;
        };
        let prefix = object_prefix(self.lease.id, self.lease.token.as_str(), testcase_id);
        let mut streams = BTreeMap::new();
        for c in outputs {
            let name = c.stream.as_str();
            let (saved, error) = match &c.data {
                None => (None, Some(ERROR_CAPTURE)),
                Some(data) => match store.put(&format!("{prefix}{name}"), data.clone()).await {
                    Ok(()) => (Some(data.len() as u64), None),
                    Err(e) => {
                        tracing::warn!(
                            submission_id = self.lease.id,
                            testcase_id,
                            stream = name,
                            "出力を保存できない: {e}"
                        );
                        (None, Some(ERROR_UPLOAD))
                    }
                },
            };
            streams.insert(
                name,
                StreamMeta {
                    size: c.size,
                    saved,
                    truncated: c.truncated,
                    error,
                },
            );
        }
        let meta = OutputsMeta { prefix, streams };
        Some(serde_json::to_string(&meta).expect("OutputsMeta は JSON にできる"))
    }
}

/// 最終結果（提出の status、point、時間、メモリ）。
pub fn summarize(sets: &[TestcaseSet], results: &[(Case, CaseResult)]) -> Verdict {
    let worst = results
        .iter()
        .fold(JudgeStatus::AC, |w, (_, r)| w.worse(r.status));
    let scores: HashMap<i64, CaseScore> = results
        .iter()
        .map(|(c, r)| {
            (
                c.testcase_id,
                CaseScore {
                    status: r.status,
                    score: r.score,
                },
            )
        })
        .collect();
    let point = if matches!(worst, JudgeStatus::IE | JudgeStatus::CE) {
        0
    } else {
        total_score(sets, &scores)
    };
    Verdict {
        status: worst.as_str().into(),
        point: Some(i32::try_from(point.clamp(i32::MIN.into(), i32::MAX.into())).unwrap_or(0)),
        execution_time: results.iter().map(|(_, r)| r.time_ms).max(),
        execution_memory: results.iter().map(|(_, r)| r.memory_kb).max(),
        compile_error: None,
    }
}

impl Reporter for SubmissionReporter<'_> {
    async fn stage(&mut self, stage: Stage) -> Result<(), JudgeError> {
        let s = match stage {
            Stage::Compiling => "CP",
            Stage::Running => "WIP",
        };
        Ok(self.db.set_status(self.lease, &Verdict::status(s)).await?)
    }

    async fn testcase(
        &mut self,
        case: &Case,
        r: &CaseResult,
        outputs: &[Captured],
    ) -> Result<(), JudgeError> {
        // 保存してから、トークンを確かめる UPDATE と同じトランザクションで INSERT する。
        let meta = self.save_outputs(case.testcase_id, outputs).await;
        Ok(self
            .db
            .insert_testcase_result(
                self.lease,
                &NewTestcaseResult {
                    testcase_id: case.testcase_id,
                    status: r.status.as_str(),
                    score: r.score,
                    execution_time: r.time_ms,
                    execution_memory: r.memory_kb,
                    outputs: meta.as_deref(),
                },
            )
            .await?)
    }

    async fn provisional(&mut self, worst: JudgeStatus) -> Result<(), JudgeError> {
        Ok(self
            .db
            .set_status(self.lease, &Verdict::status(worst.as_str()))
            .await?)
    }

    async fn compile_error(&mut self, message: &str) -> Result<(), JudgeError> {
        let v = Verdict {
            status: JudgeStatus::CE.as_str().into(),
            point: Some(0),
            execution_time: None,
            execution_memory: None,
            compile_error: Some(sanitize_text(message, COMPILE_ERROR_MAX)),
        };
        Ok(self.db.release(self.lease, &v).await?)
    }

    async fn finish(&mut self, results: &[(Case, CaseResult)]) -> Result<(), JudgeError> {
        let v = summarize(&self.sets, results);
        self.db.release(self.lease, &v).await?;
        if v.status == JudgeStatus::IE.as_str() {
            self.internal_error = Some(internal_error_reason(results));
        }
        Ok(())
    }
}

/// code_tests に書く（S10）。
pub struct CodeTestDbReporter<'a> {
    db: &'a Db,
    lease: &'a Lease,
}

impl<'a> CodeTestDbReporter<'a> {
    pub fn new(db: &'a Db, lease: &'a Lease) -> Self {
        Self { db, lease }
    }
}

impl CodeTestReporter for CodeTestDbReporter<'_> {
    async fn stage(&mut self, stage: Stage) -> Result<(), JudgeError> {
        let status = match stage {
            Stage::Compiling => "CP",
            Stage::Running => "WIP",
        };
        Ok(self
            .db
            .set_status(self.lease, &Verdict::status(status))
            .await?)
    }

    async fn compile_error(&mut self, message: &str) -> Result<(), JudgeError> {
        let v = CodeTestVerdict {
            status: CodeTestStatus::CE.as_str().into(),
            compile_error: Some(truncate_bytes(message, COMPILE_ERROR_MAX).to_string()),
            ..Default::default()
        };
        Ok(self.db.release_code_test(self.lease, &v).await?)
    }

    async fn finish(&mut self, r: &CodeTestResult) -> Result<(), JudgeError> {
        let size = |s: Option<u64>| s.and_then(|n| i64::try_from(n).ok());
        let v = CodeTestVerdict {
            status: r.status.as_str().into(),
            standard_out: Some(r.stdout.text.clone()),
            standard_error: Some(r.stderr.text.clone()),
            stdout_size: size(r.stdout.size),
            stderr_size: size(r.stderr.size),
            compile_error: None,
            exit_code: r.exit_code,
            execution_time: Some(r.time_ms),
            execution_memory: Some(r.memory_kb),
        };
        Ok(self.db.release_code_test(self.lease, &v).await?)
    }
}

/// `max_bytes` バイト以内に文字の境目で切る（code_tests は utf8mb4 なので、BMP の外の文字はそのまま）。
pub fn truncate_bytes(s: &str, max_bytes: usize) -> &str {
    &s[..s.floor_char_boundary(max_bytes.min(s.len()))]
}

/// 最終結果が IE のときの理由（IE のテストケースの名前）。
pub fn internal_error_reason(results: &[(Case, CaseResult)]) -> String {
    let names: Vec<&str> = results
        .iter()
        .filter(|(_, r)| r.status == JudgeStatus::IE)
        .map(|(c, _)| c.name.as_str())
        .collect();
    const MAX_NAMES: usize = 5;
    let list = names
        .iter()
        .take(MAX_NAMES)
        .copied()
        .collect::<Vec<_>>()
        .join("、");
    let cases = if names.len() > MAX_NAMES {
        format!(
            "テストケース {list}（ほか {} 件）が",
            names.len() - MAX_NAMES
        )
    } else {
        format!("テストケース {list} が")
    };
    format!(
        "{cases} IE（checker か interactor の終了コード 3 や異常終了。stderr は worker のログ）"
    )
}

/// DB（utf8mb3 の列を含む）に書けるようにする: BMP の外の文字を U+FFFD にし、
/// `max_bytes` バイト以内に文字の境目で切る。
pub fn sanitize_text(s: &str, max_bytes: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max_bytes));
    for c in s.chars() {
        let c = if (c as u32) > 0xFFFF { '\u{FFFD}' } else { c };
        if out.len() + c.len_utf8() > max_bytes {
            break;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::judge::scoring::AggregateType;
    use JudgeStatus::*;

    fn case(id: i64) -> Case {
        Case {
            testcase_id: id,
            name: format!("{id:02}"),
            input: PathBuf::new(),
            answer: PathBuf::new(),
        }
    }

    fn res(status: JudgeStatus, score: Option<i64>, time_ms: i32, memory_kb: i32) -> CaseResult {
        CaseResult {
            status,
            score,
            time_ms,
            memory_kb,
        }
    }

    fn sets() -> Vec<TestcaseSet> {
        vec![
            TestcaseSet {
                id: 1,
                points: 0,
                aggregate: AggregateType::None,
                testcase_ids: vec![1],
            },
            TestcaseSet {
                id: 2,
                points: 100,
                aggregate: AggregateType::None,
                testcase_ids: vec![1, 2, 3],
            },
        ]
    }

    #[test]
    fn summarize_all_ac() {
        let r = vec![
            (case(1), res(AC, None, 5, 300)),
            (case(2), res(AC, None, 12, 900)),
            (case(3), res(AC, None, 7, 400)),
        ];
        let v = summarize(&sets(), &r);
        assert_eq!(v.status, "AC");
        assert_eq!(v.point, Some(100));
        assert_eq!(v.execution_time, Some(12));
        assert_eq!(v.execution_memory, Some(900));
        assert_eq!(v.compile_error, None);
    }

    #[test]
    fn summarize_worst_and_time_includes_tle() {
        let r = vec![
            (case(1), res(AC, None, 5, 300)),
            (case(2), res(TLE, Some(0), 1100, 200)),
            (case(3), res(WA, None, 7, 400)),
        ];
        let v = summarize(&sets(), &r);
        assert_eq!(v.status, "WA");
        assert_eq!(v.point, Some(0));
        assert_eq!(v.execution_time, Some(1100));
    }

    #[test]
    fn summarize_ie_is_zero_points() {
        let s = vec![TestcaseSet {
            id: 1,
            points: 0,
            aggregate: AggregateType::Sum,
            testcase_ids: vec![1, 2],
        }];
        let r = vec![
            (case(1), res(AC, Some(50), 1, 1)),
            (case(2), res(IE, None, 1, 1)),
        ];
        let v = summarize(&s, &r);
        assert_eq!(v.status, "IE");
        assert_eq!(v.point, Some(0));
    }

    #[test]
    fn internal_error_reason_lists_ie_cases() {
        let r: Vec<_> = (1..=8)
            .map(|i| (case(i), res(if i == 2 { AC } else { IE }, None, 1, 1)))
            .collect();
        let s = internal_error_reason(&r);
        assert!(
            s.starts_with("テストケース 01、03、04、05、06（ほか 2 件）が IE"),
            "{s}"
        );
    }

    #[test]
    fn sanitize() {
        assert_eq!(sanitize_text("abc", 10), "abc");
        assert_eq!(sanitize_text("a😀b", 10), "a\u{FFFD}b");
        // 文字の境目で切る（「あ」は 3 バイト）。
        assert_eq!(sanitize_text("ああ", 5), "あ");
        assert_eq!(sanitize_text("ああ", 6), "ああ");
    }
}
