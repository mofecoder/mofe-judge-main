//! ジャッジ結果と、go-judge の status からの対応。
//!
//! 対応は判定方式によらない3つの関数に分ける。
//! - コンパイルの列: [`compile_outcome`]
//! - 実行の列（Batch でもインタラクティブの提出側でも同じ）: [`run_outcome`]
//! - checker の列（interactor も同じ）: [`program_outcome`]

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use crate::gojudge::{RunResult, Status};
use crate::lang::request::RunLimits;

/// submissions.status / testcase_results.status に書くジャッジ結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JudgeStatus {
    AC,
    WA,
    TLE,
    MLE,
    OLE,
    QLE,
    RE,
    CE,
    IE,
}

impl JudgeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AC => "AC",
            Self::WA => "WA",
            Self::TLE => "TLE",
            Self::MLE => "MLE",
            Self::OLE => "OLE",
            Self::QLE => "QLE",
            Self::RE => "RE",
            Self::CE => "CE",
            Self::IE => "IE",
        }
    }

    /// 悪いほど大きい（旧ジャッジの `to_priority` と同じ順）。
    /// `AC < TLE < MLE < OLE < QLE < WA < RE < CE < IE`
    pub fn priority(self) -> u8 {
        match self {
            Self::AC => 1,
            Self::TLE => 2,
            Self::MLE => 3,
            Self::OLE => 4,
            Self::QLE => 5,
            Self::WA => 6,
            Self::RE => 7,
            Self::CE => 8,
            Self::IE => 9,
        }
    }

    /// 2つのうち悪いほう。
    pub fn worse(self, other: Self) -> Self {
        if other.priority() > self.priority() {
            other
        } else {
            self
        }
    }

    /// testcase_results.score を 0 にする結果（提出が制限を超えた・異常終了した）。
    pub fn zero_score(self) -> bool {
        matches!(self, Self::TLE | Self::MLE | Self::OLE | Self::RE)
    }
}

impl fmt::Display for JudgeStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for JudgeStatus {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "AC" => Self::AC,
            "WA" => Self::WA,
            "TLE" => Self::TLE,
            "MLE" => Self::MLE,
            "OLE" => Self::OLE,
            "QLE" => Self::QLE,
            "RE" => Self::RE,
            "CE" => Self::CE,
            "IE" => Self::IE,
            other => return Err(format!("未知のジャッジ結果: {other}")),
        })
    }
}

/// やり直す理由（File Error、Internal Error など）。
fn retry_reason(r: &RunResult) -> String {
    match &r.error {
        Some(e) if !e.is_empty() => format!("{}: {e}", r.status),
        _ => r.status.to_string(),
    }
}

/// `files` の stdout と stderr をつなげる（コンパイルエラーの表示用）。
fn compile_message(r: &RunResult) -> String {
    let get = |k: &str| r.files.get(k).map(String::as_str).unwrap_or_default();
    let (out, err) = (get("stdout"), get("stderr"));
    match (out.is_empty(), err.is_empty()) {
        (true, _) => err.to_string(),
        (false, true) => out.to_string(),
        (false, false) => format!("{out}{err}"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileOutcome {
    /// 成果物の名前 → fileId
    Ok(BTreeMap<String, String>),
    /// compile_error に書く文字列
    CE(String),
    /// go-judge の不調。最初からやり直す。
    Retry(String),
}

/// コンパイルの結果。`artifacts` は languages.toml の成果物（1つでも欠ければ CE）。
///
/// stdout と stderr の collector は上限を超えてもコンパイラを止めず、超えたぶんを捨てるだけ。
/// go-judge は終了コードが 0 のときだけ Output Limit Exceeded にするので、成果物がそろって
/// いれば成功とする（`-Wall -Wextra` の警告が 64 KiB を超えても CE にしない）。
pub fn compile_outcome(r: &RunResult, artifacts: &[String]) -> CompileOutcome {
    let msg = compile_message(r);
    let with_note = |note: &str| {
        if msg.is_empty() {
            note.to_string()
        } else {
            format!("{note}\n{msg}")
        }
    };
    let missing: Vec<&str> = artifacts
        .iter()
        .filter(|a| !r.file_ids.contains_key(*a))
        .map(String::as_str)
        .collect();
    match &r.status {
        Status::Accepted => {
            if missing.is_empty() {
                CompileOutcome::Ok(r.file_ids.clone())
            } else {
                CompileOutcome::CE(with_note(&format!(
                    "コンパイルの成果物がありません: {}",
                    missing.join(", ")
                )))
            }
        }
        Status::OutputLimitExceeded if r.exit_status == 0 && missing.is_empty() => {
            CompileOutcome::Ok(r.file_ids.clone())
        }
        Status::NonzeroExitStatus | Status::Signalled | Status::DangerousSyscall => {
            CompileOutcome::CE(msg)
        }
        Status::TimeLimitExceeded => {
            CompileOutcome::CE(with_note("コンパイルの制限時間を超えました"))
        }
        Status::MemoryLimitExceeded => {
            CompileOutcome::CE(with_note("コンパイル時のメモリ制限を超えました"))
        }
        Status::OutputLimitExceeded => {
            CompileOutcome::CE(with_note("コンパイルの出力が上限を超えました"))
        }
        Status::FileError | Status::InternalError | Status::Unknown(_) => {
            CompileOutcome::Retry(retry_reason(r))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    /// 制限内で正常終了した。判定用プログラムにかける。
    ToJudge,
    /// その時点で結果が決まる（TLE、MLE、OLE、RE）。
    Final(JudgeStatus),
    Retry(String),
}

/// 実行（提出のプログラム）の結果。
///
/// cpuLimit と clockLimit は TL より長いので、go-judge が Accepted（や異常終了）を返しても
/// `max(time, runTime) > TL` なら TLE、`memory > メモリ上限` なら MLE にする（D4）。
/// 順番は旧ジャッジと同じく TLE、MLE、RE。
///
/// stderr は結果の判定に使わないので、stderr の collector だけが上限を超えた Output Limit Exceeded は
/// 正常終了として扱う（超えたぶんは捨てる）。stdout も超えていれば OLE。
pub fn run_outcome(r: &RunResult, limits: RunLimits) -> RunOutcome {
    let over_time = r.judge_time() > limits.time_limit_ms * 1_000_000;
    let over_memory = r.memory > limits.memory_limit;
    let status = if r.status == Status::OutputLimitExceeded && only_stderr_exceeded(r) {
        &Status::Accepted
    } else {
        &r.status
    };
    match status {
        Status::Accepted
        | Status::NonzeroExitStatus
        | Status::Signalled
        | Status::DangerousSyscall => {
            if over_time {
                RunOutcome::Final(JudgeStatus::TLE)
            } else if over_memory {
                RunOutcome::Final(JudgeStatus::MLE)
            } else if *status == Status::Accepted {
                RunOutcome::ToJudge
            } else {
                RunOutcome::Final(JudgeStatus::RE)
            }
        }
        Status::TimeLimitExceeded => RunOutcome::Final(JudgeStatus::TLE),
        Status::MemoryLimitExceeded => RunOutcome::Final(JudgeStatus::MLE),
        Status::OutputLimitExceeded => RunOutcome::Final(JudgeStatus::OLE),
        Status::FileError | Status::InternalError | Status::Unknown(_) => {
            RunOutcome::Retry(retry_reason(r))
        }
    }
}

/// 上限を超えた collector が stderr だけか。
fn only_stderr_exceeded(r: &RunResult) -> bool {
    let mut names = r.exceeded_collectors().peekable();
    names.peek().is_some() && names.all(|n| n == "stderr")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramOutcome {
    /// 出力を [`crate::judge::testlib`] で解釈する（testlib は WA のとき 0 以外で終わる）。
    Parse,
    /// 判定用プログラム自体の失敗。
    IE(String),
    Retry(String),
}

/// 判定用プログラム（checker、interactor）の結果。
pub fn program_outcome(r: &RunResult) -> ProgramOutcome {
    match &r.status {
        Status::Accepted | Status::NonzeroExitStatus => ProgramOutcome::Parse,
        Status::Signalled
        | Status::TimeLimitExceeded
        | Status::MemoryLimitExceeded
        | Status::OutputLimitExceeded
        | Status::DangerousSyscall => ProgramOutcome::IE(format!(
            "判定用プログラムが異常終了した: {} (exit {})",
            r.status, r.exit_status
        )),
        Status::FileError | Status::InternalError | Status::Unknown(_) => {
            ProgramOutcome::Retry(retry_reason(r))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> RunResult {
        let text = std::fs::read_to_string(format!(
            "{}/tests/fixtures/gojudge/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let mut v: Vec<RunResult> = serde_json::from_str(&text).unwrap();
        v.remove(0)
    }

    fn status(s: &str) -> RunResult {
        serde_json::from_value(serde_json::json!({ "status": s })).unwrap()
    }

    const LIMITS: RunLimits = RunLimits {
        time_limit_ms: 2000,
        memory_limit: 1_024_000 * 1024,
    };

    #[test]
    fn priority_order() {
        use JudgeStatus::*;
        let order = [AC, TLE, MLE, OLE, QLE, WA, RE, CE, IE];
        for w in order.windows(2) {
            assert!(w[0].priority() < w[1].priority(), "{:?}", w);
            assert_eq!(w[0].worse(w[1]), w[1]);
            assert_eq!(w[1].worse(w[0]), w[1]);
        }
        for s in order {
            assert_eq!(s.as_str().parse::<JudgeStatus>().unwrap(), s);
        }
        assert!("WJ".parse::<JudgeStatus>().is_err());
    }

    // ---- コンパイルの列 ----

    #[test]
    fn compile_accepted_with_artifact() {
        let r = fixture("accepted_copyout_cached.json");
        match compile_outcome(&r, &["hello".into()]) {
            CompileOutcome::Ok(ids) => assert_eq!(ids["hello"], "L35NRCB3"),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn compile_accepted_without_artifact_is_ce() {
        let r = fixture("accepted.json");
        match compile_outcome(&r, &["Main".into()]) {
            CompileOutcome::CE(m) => {
                assert!(m.starts_with("コンパイルの成果物がありません: Main"), "{m}");
                assert!(m.contains("Hello, World!"), "{m}");
            }
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn compile_nonzero_signalled_syscall_are_ce() {
        for name in ["nonzero_exit_status.json", "signalled.json"] {
            assert!(matches!(
                compile_outcome(&fixture(name), &[]),
                CompileOutcome::CE(_)
            ));
        }
        assert!(matches!(
            compile_outcome(&status("Dangerous Syscall"), &[]),
            CompileOutcome::CE(_)
        ));
    }

    #[test]
    fn compile_message_joins_stdout_and_stderr() {
        let r: RunResult = serde_json::from_value(serde_json::json!({
            "status": "Nonzero Exit Status", "exitStatus": 1,
            "files": { "stdout": "out\n", "stderr": "err\n" }
        }))
        .unwrap();
        assert_eq!(
            compile_outcome(&r, &[]),
            CompileOutcome::CE("out\nerr\n".into())
        );
    }

    #[test]
    fn compile_limits_are_ce_with_note() {
        let cases = [
            (
                "time_limit_exceeded.json",
                "コンパイルの制限時間を超えました",
            ),
            (
                "memory_limit_exceeded.json",
                "コンパイル時のメモリ制限を超えました",
            ),
            (
                "output_limit_exceeded.json",
                "コンパイルの出力が上限を超えました",
            ),
        ];
        for (name, note) in cases {
            match compile_outcome(&fixture(name), &["Main".into()]) {
                CompileOutcome::CE(m) => assert!(m.starts_with(note), "{name}: {m}"),
                o => panic!("{name}: {o:?}"),
            }
        }
    }

    /// 警告が collector の上限（64 KiB）を超えても、終了コード 0 で成果物がそろえば成功。
    #[test]
    fn compile_output_exceeded_with_artifacts_is_ok() {
        let r = fixture("compile_output_limit_exceeded_with_artifact.json");
        assert_eq!(r.status, Status::OutputLimitExceeded);
        assert_eq!(r.exceeded_collectors().collect::<Vec<_>>(), ["stderr"]);
        match compile_outcome(&r, &["Main".into()]) {
            CompileOutcome::Ok(ids) => assert_eq!(ids["Main"], "CY4UEX7Y"),
            o => panic!("{o:?}"),
        }
        // 成果物が欠けていれば今までどおり CE
        match compile_outcome(&r, &["Main".into(), "Other".into()]) {
            CompileOutcome::CE(m) => {
                assert!(m.starts_with("コンパイルの出力が上限を超えました"), "{m}")
            }
            o => panic!("{o:?}"),
        }
    }

    /// 出力が上限を超えて失敗したコンパイルは Nonzero Exit Status のまま（CE、出力は切り詰め）。
    #[test]
    fn compile_nonzero_with_output_exceeded_is_ce() {
        let r = fixture("compile_nonzero_output_exceeded.json");
        assert!(r.file_ids.is_empty());
        match compile_outcome(&r, &["Main".into()]) {
            CompileOutcome::CE(m) => assert!(m.contains("unused variable"), "{m}"),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn compile_file_error_internal_error_retry() {
        assert!(matches!(
            compile_outcome(&fixture("internal_error.json"), &[]),
            CompileOutcome::Retry(m) if m.starts_with("Internal Error: execve")
        ));
        assert!(matches!(
            compile_outcome(&status("File Error"), &[]),
            CompileOutcome::Retry(_)
        ));
        assert!(matches!(
            compile_outcome(&status("Something New"), &[]),
            CompileOutcome::Retry(_)
        ));
    }

    // ---- 実行の列 ----

    #[test]
    fn run_accepted_goes_to_checker() {
        assert_eq!(
            run_outcome(&fixture("accepted.json"), LIMITS),
            RunOutcome::ToJudge
        );
    }

    /// D4: Accepted でも max(time, runTime) が TL を超えれば TLE。
    #[test]
    fn run_accepted_over_time_is_tle() {
        let mut r = fixture("accepted.json");
        r.run_time = 2_000_000_001; // sleep のように CPU 時間は小さいが wall が長い
        assert_eq!(run_outcome(&r, LIMITS), RunOutcome::Final(JudgeStatus::TLE));
        r.run_time = 2_000_000_000; // ちょうど TL は AC 側
        assert_eq!(run_outcome(&r, LIMITS), RunOutcome::ToJudge);
        r.run_time = 0;
        r.time = 2_100_000_000;
        assert_eq!(run_outcome(&r, LIMITS), RunOutcome::Final(JudgeStatus::TLE));
    }

    #[test]
    fn run_accepted_over_memory_is_mle() {
        let mut r = fixture("accepted.json");
        r.memory = LIMITS.memory_limit + 1;
        assert_eq!(run_outcome(&r, LIMITS), RunOutcome::Final(JudgeStatus::MLE));
    }

    /// stderr だけが上限（4 KiB）を超えた OLE は正常終了として扱う。
    #[test]
    fn run_stderr_exceeded_goes_to_checker() {
        let mut r = fixture("run_stderr_exceeded.json");
        assert_eq!(r.status, Status::OutputLimitExceeded);
        assert_eq!(run_outcome(&r, LIMITS), RunOutcome::ToJudge);
        r.run_time = LIMITS.time_limit_ms * 1_000_000 + 1;
        assert_eq!(run_outcome(&r, LIMITS), RunOutcome::Final(JudgeStatus::TLE));
        // 終了コードが 0 でなければ go-judge は OLE にしない（RE）
        assert_eq!(
            run_outcome(&fixture("run_stderr_exceeded_nonzero.json"), LIMITS),
            RunOutcome::Final(JudgeStatus::RE)
        );
    }

    #[test]
    fn run_stdout_exceeded_is_ole() {
        for name in [
            "output_limit_exceeded.json",
            "run_stdout_and_stderr_exceeded.json",
        ] {
            assert_eq!(
                run_outcome(&fixture(name), LIMITS),
                RunOutcome::Final(JudgeStatus::OLE),
                "{name}"
            );
        }
        // fileError が無い OLE も OLE
        assert_eq!(
            run_outcome(&status("Output Limit Exceeded"), LIMITS),
            RunOutcome::Final(JudgeStatus::OLE)
        );
    }

    #[test]
    fn run_nonzero_signalled_syscall_are_re() {
        for r in [
            fixture("nonzero_exit_status.json"),
            fixture("signalled.json"),
            status("Dangerous Syscall"),
        ] {
            assert_eq!(run_outcome(&r, LIMITS), RunOutcome::Final(JudgeStatus::RE));
        }
    }

    /// 異常終了でも時間を超えていれば TLE（旧ジャッジと同じく TLE を先に見る）。
    #[test]
    fn run_nonzero_over_time_is_tle() {
        let mut r = fixture("nonzero_exit_status.json");
        r.time = 2_100_000_000;
        assert_eq!(run_outcome(&r, LIMITS), RunOutcome::Final(JudgeStatus::TLE));
    }

    #[test]
    fn run_limits() {
        let cases = [
            ("time_limit_exceeded.json", JudgeStatus::TLE),
            ("memory_limit_exceeded.json", JudgeStatus::MLE),
            ("output_limit_exceeded.json", JudgeStatus::OLE),
        ];
        for (name, want) in cases {
            assert_eq!(
                run_outcome(&fixture(name), LIMITS),
                RunOutcome::Final(want),
                "{name}"
            );
        }
    }

    #[test]
    fn run_file_error_internal_error_retry() {
        for r in [fixture("internal_error.json"), status("File Error")] {
            assert!(matches!(run_outcome(&r, LIMITS), RunOutcome::Retry(_)));
        }
    }

    /// インタラクティブの提出側も同じ関数で見る（fixture は gojudge-facts.md の「インタラクティブ（pipeMapping）」）。
    #[test]
    fn run_interactive_submission_side() {
        let text = std::fs::read_to_string(format!(
            "{}/tests/fixtures/gojudge/interactive_pipe_tle.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let v: Vec<RunResult> = serde_json::from_str(&text).unwrap();
        let limits = RunLimits {
            time_limit_ms: 1000,
            ..LIMITS
        };
        assert_eq!(
            run_outcome(&v[0], limits),
            RunOutcome::Final(JudgeStatus::TLE)
        );
        assert_eq!(program_outcome(&v[1]), ProgramOutcome::Parse);
    }

    // ---- checker の列 ----

    #[test]
    fn program_accepted_and_nonzero_are_parsed() {
        assert_eq!(
            program_outcome(&fixture("accepted.json")),
            ProgramOutcome::Parse
        );
        assert_eq!(
            program_outcome(&fixture("nonzero_exit_status.json")),
            ProgramOutcome::Parse
        );
    }

    #[test]
    fn program_abnormal_is_ie() {
        for r in [
            fixture("signalled.json"),
            fixture("time_limit_exceeded.json"),
            fixture("memory_limit_exceeded.json"),
            fixture("output_limit_exceeded.json"),
            status("Dangerous Syscall"),
        ] {
            assert!(
                matches!(program_outcome(&r), ProgramOutcome::IE(_)),
                "{}",
                r.status
            );
        }
    }

    #[test]
    fn program_file_error_internal_error_retry() {
        for r in [fixture("internal_error.json"), status("File Error")] {
            assert!(matches!(program_outcome(&r), ProgramOutcome::Retry(_)));
        }
    }

    #[test]
    fn zero_score_statuses() {
        use JudgeStatus::*;
        for s in [TLE, MLE, OLE, RE] {
            assert!(s.zero_score());
        }
        for s in [AC, WA, QLE, CE, IE] {
            assert!(!s.zero_score());
        }
    }
}
