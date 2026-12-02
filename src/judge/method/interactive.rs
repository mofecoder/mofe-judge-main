//! インタラクティブの問題: 提出と interactor をパイプでつないで1回の `/run` で動かす。
//!
//! 結果は D5（decisions.md の「インタラクティブ」）の順で決める（[`decide`]）。
//! 1. interactor の失敗（終了コード 3、異常終了、タイムアウト、tout が上限を超えた）→ IE
//! 2. 提出の TLE / MLE（OLE も。提出の stdout はパイプなので普通は出ない）
//! 3. interactor の WA（tout の `MofeJudge::Status(QLE|OLE)` を含む）
//! 4. 提出の RE
//! 5. AC（点数は tout の `MofeJudge::Score`）
//!
//! interactor が SIGPIPE で終わったときは、提出が先に終わって書けなくなったので
//! interactor の失敗ではなく WA とする（gojudge-facts.md の「インタラクティブ」）。

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::{Case, CaseContext, CaseOutcome, CaseResult};
use crate::gojudge::{CmdFile, RunResult, Status};
use crate::judge::capture::{Captured, Stream};
use crate::judge::runner::JudgeError;
use crate::judge::status::{JudgeStatus, ProgramOutcome, RunOutcome, program_outcome, run_outcome};
use crate::judge::testlib;
use crate::lang::request::{self, INTERACTOR, RunLimits, TOUT};

/// SIGPIPE のシグナル番号。
const SIGPIPE: i64 = 13;

/// インタラクティブの問題の判定方式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interactive {
    /// コンパイル済みの interactor（go-judge から見えるパス）
    pub interactor: PathBuf,
}

/// ケース1件のジャッジ結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// 結果が決まった。`ie` は IE にした理由（ログに残す）。
    Final {
        result: CaseResult,
        ie: Option<String>,
    },
    /// go-judge の不調。最初からやり直す。
    Retry(String),
}

impl Interactive {
    pub async fn execute(
        &self,
        cx: &CaseContext<'_>,
        case: &Case,
    ) -> Result<CaseOutcome, JudgeError> {
        let interactor_copy_in = BTreeMap::from([
            (
                INTERACTOR.to_string(),
                CmdFile::src(self.interactor.to_string_lossy()),
            ),
            (
                "in.txt".to_string(),
                CmdFile::src(case.input.to_string_lossy()),
            ),
            (
                "ans.txt".to_string(),
                CmdFile::src(case.answer.to_string_lossy()),
            ),
        ]);
        // interactor は提出と同じコアで動かす（往復の多い提出は別のコアより速い。decisions.md）。
        let mut req = request::interactive_run(
            cx.lang,
            cx.copy_in.clone(),
            cx.limits,
            Some(cx.cpu_set),
            interactor_copy_in,
            Some(cx.cpu_set),
        );
        if cx.capture.wants(Stream::UserStderr) {
            req = request::with_stderr_max(req, cx.capture.max_bytes());
        }
        let mut results = cx.runner.run(&req).await?.into_iter();
        let (Some(user), Some(interactor)) = (results.next(), results.next()) else {
            return Err(JudgeError::Retry(
                "go-judge の結果が 2 つ（提出と interactor）でない".into(),
            ));
        };
        match decide(&user, &interactor, cx.limits) {
            Decision::Final { result, ie } => {
                if let Some(reason) = ie {
                    tracing::error!(
                        testcase = case.name,
                        stderr = interactor.files.get("stderr").map(String::as_str),
                        "{reason}"
                    );
                }
                let mut outputs = capture(cx, &user, &interactor);
                outputs.sort_by_key(|c| c.stream);
                Ok(CaseOutcome { result, outputs })
            }
            Decision::Retry(m) => Err(JudgeError::Retry(m)),
        }
    }
}

/// 提出と interactor の結果から、ケース1件の結果を D5 の順で決める。時間とメモリは提出の値。
pub fn decide(user: &RunResult, interactor: &RunResult, limits: RunLimits) -> Decision {
    let ie = |reason: String| Decision::Final {
        result: CaseResult::from_run(user, JudgeStatus::IE, None),
        ie: Some(reason),
    };
    let user_outcome = run_outcome(user, limits);
    if let RunOutcome::Retry(m) = &user_outcome {
        return Decision::Retry(format!("提出: {m}"));
    }

    // 1. interactor の失敗。tout が上限を超えると go-judge は File Error にするが、不調ではない。
    if interactor
        .file_error
        .iter()
        .any(|e| e.name == TOUT && e.kind == "CopyOutSizeExceeded")
    {
        return ie(format!(
            "interactor の tout（{TOUT}）が上限（{} バイト）を超えた",
            request::TOUT_MAX
        ));
    }
    let sigpipe = interactor.status == Status::Signalled && interactor.exit_status == SIGPIPE;
    let verdict = if sigpipe {
        // 提出が先に終わり、interactor が書けなくなった（interactor の失敗ではない）。
        testlib::ProgramResult {
            status: JudgeStatus::WA,
            score: None,
        }
    } else {
        match program_outcome(interactor) {
            ProgramOutcome::Parse => {
                let get = |k: &str| {
                    interactor
                        .files
                        .get(k)
                        .map(String::as_str)
                        .unwrap_or_default()
                };
                let v = testlib::interpret(interactor.exit_status, get(TOUT), get("stderr"));
                if v.status == JudgeStatus::IE {
                    return ie("interactor が失敗した（終了コード 3）".into());
                }
                v
            }
            ProgramOutcome::IE(m) => return ie(m),
            ProgramOutcome::Retry(m) => return Decision::Retry(format!("interactor: {m}")),
        }
    };

    let result = match user_outcome {
        // 2. 提出の TLE / MLE（/ OLE）
        RunOutcome::Final(s @ (JudgeStatus::TLE | JudgeStatus::MLE | JudgeStatus::OLE)) => {
            CaseResult::from_run(user, s, Some(0))
        }
        // 3. interactor の WA（QLE、OLE を含む）。点数は testlib::interpret と同じく tout から。
        _ if verdict.status != JudgeStatus::AC => {
            CaseResult::from_run(user, verdict.status, verdict.score)
        }
        // 4. 提出の RE
        RunOutcome::Final(s) => CaseResult::from_run(user, s, Some(0)),
        // 5. AC
        RunOutcome::ToJudge => CaseResult::from_run(user, JudgeStatus::AC, verdict.score),
        RunOutcome::Retry(_) => unreachable!("先に返している"),
    };
    Decision::Final { result, ie: None }
}

/// デバッグ提出で保存するもの: 提出の stderr、interactor の tout（`interactor_stdout`）と stderr。
/// 提出の stdout はパイプで interactor に渡るので保存しない（proxy はジャッジ結果を変えるので使わない）。
fn capture(cx: &CaseContext<'_>, user: &RunResult, interactor: &RunResult) -> Vec<Captured> {
    let max = cx.capture.max_bytes();
    let mut outputs = Vec::new();
    for (stream, r, name) in [
        (Stream::UserStderr, user, "stderr"),
        (Stream::InteractorStdout, interactor, TOUT),
        (Stream::InteractorStderr, interactor, "stderr"),
    ] {
        if !cx.capture.wants(stream) {
            continue;
        }
        let exceeded = r.exceeded_collectors().any(|n| n == name);
        let too_large = r
            .file_error
            .iter()
            .any(|e| e.name == name && e.kind == "CopyOutSizeExceeded");
        outputs.push(match r.files.get(name) {
            Some(text) => Captured::from_text(stream, text, exceeded, max),
            // tout を作らなかった interactor は、空の tout として扱う。
            None if name == TOUT && !too_large && r.status != Status::InternalError => {
                Captured::from_text(stream, "", false, max)
            }
            None => Captured::failed(stream),
        });
    }
    outputs
}

#[cfg(test)]
mod tests {
    use super::*;
    use JudgeStatus::*;

    fn fixture(name: &str) -> (RunResult, RunResult) {
        let text = std::fs::read_to_string(format!(
            "{}/tests/fixtures/gojudge/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let mut v: Vec<RunResult> = serde_json::from_str(&text).unwrap();
        let b = v.pop().unwrap();
        (v.pop().unwrap(), b)
    }

    fn result(v: serde_json::Value) -> RunResult {
        serde_json::from_value(v).unwrap()
    }

    fn accepted() -> RunResult {
        result(
            serde_json::json!({"status": "Accepted", "time": 1_000_000, "runTime": 2_000_000, "memory": 262144}),
        )
    }

    fn interactor(status: &str, exit: i64, tout: Option<&str>, stderr: &str) -> RunResult {
        let mut files = serde_json::json!({ "stderr": stderr });
        if let Some(t) = tout {
            files["out.txt"] = t.into();
        }
        result(serde_json::json!({"status": status, "exitStatus": exit, "files": files}))
    }

    const LIMITS: RunLimits = RunLimits {
        time_limit_ms: 1000,
        memory_limit: 1_024_000 * 1024,
    };

    fn status_score(d: Decision) -> (JudgeStatus, Option<i64>) {
        match d {
            Decision::Final { result, .. } => (result.status, result.score),
            Decision::Retry(m) => panic!("Retry: {m}"),
        }
    }

    #[test]
    fn ac_with_score_from_tout() {
        let (u, i) = fixture("interactive_s12_ac.json");
        let d = decide(&u, &i, LIMITS);
        let Decision::Final { result, ie } = d else {
            panic!()
        };
        assert_eq!((result.status, result.score), (AC, Some(92)));
        assert_eq!(ie, None);
        // 時間とメモリは提出の値（D4: max(time, runTime)）。
        assert_eq!(
            result.time_ms,
            i32::try_from(u.judge_time() / 1_000_000).unwrap()
        );
        assert_eq!(result.memory_kb, 256);
    }

    #[test]
    fn ac_without_tout() {
        let (u, i) = fixture("interactive_s12_tout_none.json");
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (AC, None));
    }

    /// 1. tout が上限を超えると File Error になるが、やり直さずに IE。
    #[test]
    fn tout_exceeded_is_ie() {
        let (u, i) = fixture("interactive_s12_tout_exceeded.json");
        let d = decide(&u, &i, LIMITS);
        let Decision::Final { result, ie } = d else {
            panic!("{d:?}")
        };
        assert_eq!((result.status, result.score), (IE, None));
        assert!(ie.unwrap().contains("tout"));
    }

    /// 1. interactor の失敗は、提出が TLE でも IE。
    #[test]
    fn interactor_failure_is_ie_first() {
        let tle = result(
            serde_json::json!({"status": "Time Limit Exceeded", "exitStatus": 9, "time": 1_200_000_000u64}),
        );
        for i in [
            interactor("Nonzero Exit Status", 3, None, "FAIL bad input"),
            interactor("Signalled", 11, None, ""),
            interactor("Time Limit Exceeded", 9, None, ""),
            interactor("Memory Limit Exceeded", 9, None, ""),
            interactor("Output Limit Exceeded", 0, None, ""),
        ] {
            for u in [accepted(), tle.clone()] {
                let d = decide(&u, &i, LIMITS);
                assert_eq!(status_score(d.clone()), (IE, None), "{i:?}");
                assert!(matches!(d, Decision::Final { ie: Some(_), .. }));
            }
        }
    }

    /// 2. 提出の TLE は interactor の WA より先（flush を忘れて両方が待ったとき）。
    #[test]
    fn noflush_is_tle() {
        let (u, i) = fixture("interactive_s12_noflush.json");
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (TLE, Some(0)));
        // gojudge-facts.md の「インタラクティブ（pipeMapping）」の fixture: 提出がビジーループで TLE。
        let (u, i) = fixture("interactive_pipe_tle.json");
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (TLE, Some(0)));
    }

    /// 2. wall 時間（interactor を待つ時間を含む）が TL を超えれば TLE。
    #[test]
    fn wall_over_tl_is_tle() {
        let mut u = accepted();
        u.run_time = 1_000_000_001;
        let i = interactor("Accepted", 0, Some("MofeJudge::Score(5)"), "ok");
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (TLE, Some(0)));
    }

    #[test]
    fn mle() {
        let mut u = accepted();
        u.memory = LIMITS.memory_limit + 1;
        let i = interactor("Nonzero Exit Status", 1, None, "wrong answer EOF");
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (MLE, Some(0)));
    }

    /// 3. interactor の WA は提出の RE より先（RE で EOF を読んだ interactor は WA）。
    #[test]
    fn interactor_wa_beats_re() {
        let (u, i) = fixture("interactive_pipe_re.json");
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (WA, None));
        // interactor が先に終わって、書き続けた提出が SIGPIPE。tout の QLE。
        let (u, i) = fixture("interactive_s12_early_sigpipe.json");
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (QLE, None));
        let (u, i) = fixture("interactive_s12_flood_qle.json");
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (QLE, None));
        let (u, i) = fixture("interactive_s12_early_read.json");
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (QLE, None));
    }

    /// 提出が先に終わり、書いていた interactor が SIGPIPE: IE ではなく WA。
    #[test]
    fn interactor_sigpipe_is_wa() {
        let (u, i) = fixture("interactive_s12_user_exit_sigpipe.json");
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (WA, None));
        // 提出が正常終了していても WA（やり取りを終えずに終わった）。
        let i = interactor("Signalled", 13, None, "");
        assert_eq!(status_score(decide(&accepted(), &i, LIMITS)), (WA, None));
        // 提出が TLE なら TLE。
        let mut u = accepted();
        u.time = 1_100_000_000;
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (TLE, Some(0)));
    }

    /// 4. interactor が ok なのに提出が異常終了したら RE。
    #[test]
    fn re_when_interactor_ok() {
        let u = result(serde_json::json!({"status": "Nonzero Exit Status", "exitStatus": 1}));
        let i = interactor("Accepted", 0, Some("MofeJudge::Score(10)"), "ok");
        assert_eq!(status_score(decide(&u, &i, LIMITS)), (RE, Some(0)));
    }

    /// WA でも tout の点数は読む（checker と同じ）。
    #[test]
    fn partial_score_on_wa() {
        let i = interactor(
            "Nonzero Exit Status",
            1,
            Some("MofeJudge::Score(30)\n"),
            "wrong answer",
        );
        assert_eq!(
            status_score(decide(&accepted(), &i, LIMITS)),
            (WA, Some(30))
        );
    }

    #[test]
    fn gojudge_failure_is_retry() {
        let ie = result(serde_json::json!({"status": "Internal Error", "error": "x"}));
        let i = interactor("Accepted", 0, None, "ok");
        assert!(matches!(decide(&ie, &i, LIMITS), Decision::Retry(_)));
        assert!(matches!(
            decide(&accepted(), &ie, LIMITS),
            Decision::Retry(_)
        ));
        // tout 以外の File Error もやり直す。
        let fe = result(
            serde_json::json!({"status": "File Error", "fileError": [{"name": "stderr", "type": "CopyOutOpen"}]}),
        );
        assert!(matches!(
            decide(&accepted(), &fe, LIMITS),
            Decision::Retry(_)
        ));
    }
}
