//! コードテスト（S10）: 任意の入力でコードを1回だけ実行する方式。
//!
//! テストケースも判定用プログラムも無い。コンパイル（[`pipeline::compile_source`]、提出と共有）→
//! 1回の実行 → 書き先（[`CodeTestReporter`]）への記録。lease、後片付け、IE の通知は呼び出し側
//! （段階 B の `pipeline::judge_code_test`）が提出と同じように行う。
//!
//! 出力は stdout と stderr の両方を copyOutCached で受け取り、`GET /file` で先頭だけ読む。
//! 元のバイト数（Content-Length）を `stdout_size` / `stderr_size` に書き、画面で「残り N バイト」を
//! 出せるようにする（decisions.md の「コードテスト（S10）」）。

use std::collections::BTreeMap;

use super::job::Stage;
use super::pipeline::{Compiled, Slot, compile_source};
use super::runner::{JudgeError, Runner};
use super::status::{JudgeStatus, RunOutcome, run_outcome};
use crate::gojudge::{CmdFile, RunResult, Status};
use crate::lang::Language;
use crate::lang::request::{self, CODE_TEST_LIMITS};
use crate::slot::cpu_set;

/// `standard_out` / `standard_error` に書く上限（文字）。
pub const OUTPUT_MAX_CHARS: usize = 100_000;
/// 先頭 [`OUTPUT_MAX_CHARS`] 文字を作るのに `GET /file` で読むバイト数。1文字は最大 4 バイトで、
/// UTF-8 でないバイトは 1 バイト以上で U+FFFD 1文字になる。末尾で文字が切れても足りるよう + 3。
pub const OUTPUT_HEAD_BYTES: u64 = 4 * OUTPUT_MAX_CHARS as u64 + 3;

/// `code_tests.status` の最終結果（判定中は WJ → CP → WIP）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CodeTestStatus {
    OK,
    CE,
    TLE,
    MLE,
    OLE,
    RE,
    IE,
}

impl CodeTestStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OK => "OK",
            Self::CE => "CE",
            Self::TLE => "TLE",
            Self::MLE => "MLE",
            Self::OLE => "OLE",
            Self::RE => "RE",
            Self::IE => "IE",
        }
    }
}

impl std::fmt::Display for CodeTestStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 出力1つ（stdout か stderr）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Output {
    /// 先頭 [`OUTPUT_MAX_CHARS`] 文字（UTF-8 でないバイトは U+FFFD）
    pub text: String,
    /// 元のバイト数。collector の上限（64 MiB）を超えたら分からないので None
    pub size: Option<u64>,
}

impl Output {
    /// `GET /file` で読んだ先頭のバイト列と、元の大きさから作る。
    pub fn from_head(head: &[u8], size: Option<u64>) -> Self {
        Self {
            text: first_chars(&String::from_utf8_lossy(head), OUTPUT_MAX_CHARS),
            size,
        }
    }
}

/// 先頭 `max` 文字。
pub fn first_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => s[..i].to_string(),
        None => s.to_string(),
    }
}

/// 1回の実行の結果（CE と IE 以外）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeTestResult {
    /// OK、TLE、MLE、OLE、RE のどれか
    pub status: CodeTestStatus,
    pub stdout: Output,
    pub stderr: Output,
    /// [`exit_code`] の規則
    pub exit_code: Option<i32>,
    /// ms（D4: max(time, runTime)）
    pub time_ms: i32,
    /// KB
    pub memory_kb: i32,
}

/// 実行の結果から status を決める。提出の実行と同じ [`run_outcome`] を使い、判定用プログラムに
/// かける（制限内で正常終了した）ときが OK。
pub fn status_of(r: &RunResult) -> Result<CodeTestStatus, JudgeError> {
    match run_outcome(r, CODE_TEST_LIMITS) {
        RunOutcome::ToJudge => Ok(CodeTestStatus::OK),
        RunOutcome::Final(JudgeStatus::TLE) => Ok(CodeTestStatus::TLE),
        RunOutcome::Final(JudgeStatus::MLE) => Ok(CodeTestStatus::MLE),
        RunOutcome::Final(JudgeStatus::OLE) => Ok(CodeTestStatus::OLE),
        RunOutcome::Final(JudgeStatus::RE) => Ok(CodeTestStatus::RE),
        RunOutcome::Final(other) => Err(JudgeError::Fatal(format!(
            "コードテストの実行の結果が {other}"
        ))),
        RunOutcome::Retry(m) => Err(JudgeError::Retry(m)),
    }
}

/// `code_tests.exit_code`: OK は 0、RE は終了コード（シグナルなら 128 + 番号。シェルと同じ）。
/// TLE、MLE、OLE は NULL（制限で止めたので、終了コードに意味が無い）。
/// Dangerous Syscall（seccomp）の RE も、番号の意味を確かめていないので NULL。
pub fn exit_code(status: CodeTestStatus, r: &RunResult) -> Option<i32> {
    match status {
        CodeTestStatus::OK => Some(0),
        CodeTestStatus::RE => match r.status {
            Status::NonzeroExitStatus => i32::try_from(r.exit_status).ok(),
            Status::Signalled => i32::try_from(r.exit_status).ok().map(|n| 128 + n),
            _ => None,
        },
        _ => None,
    }
}

/// コードテストの結果の書き先（段階 B で code_tests に書く）。どの書き込みも、lease を失っていれば
/// [`JudgeError::LostLease`]。
#[allow(async_fn_in_trait)]
pub trait CodeTestReporter {
    /// 判定の段階（CP、WIP）。
    async fn stage(&mut self, stage: Stage) -> Result<(), JudgeError>;
    /// コンパイルエラーで終わる（lease を手放す）。
    async fn compile_error(&mut self, message: &str) -> Result<(), JudgeError>;
    /// 実行が終わった（結果を書いて lease を手放す）。
    async fn finish(&mut self, result: &CodeTestResult) -> Result<(), JudgeError>;
}

/// コンパイル → 1回の実行 → 記録。作った fileId は `runner` が覚えているので、呼び出し側が
/// 成功・失敗・中断のどれでも [`Runner::cleanup`] を呼ぶ。
pub async fn execute<R: CodeTestReporter>(
    runner: &Runner,
    slot: &Slot<'_>,
    lang: &Language,
    source: &str,
    stdin: &str,
    reporter: &mut R,
) -> Result<(), JudgeError> {
    reporter.stage(Stage::Compiling).await?;
    let copy_in = match compile_source(runner, slot, lang, source).await? {
        Compiled::Run(copy_in) => copy_in,
        Compiled::CE(m) => return reporter.compile_error(&m).await,
    };
    reporter.stage(Stage::Running).await?;
    let result = run_once(runner, lang, copy_in, stdin, &cpu_set(&[slot.core])).await?;
    reporter.finish(&result).await
}

/// 1回だけ実行し、stdout と stderr の先頭を読む。出力の fileId は読んだらすぐ消す。
pub async fn run_once(
    runner: &Runner,
    lang: &Language,
    copy_in: BTreeMap<String, CmdFile>,
    stdin: &str,
    cpu_set: &str,
) -> Result<CodeTestResult, JudgeError> {
    let req = request::code_test_run(lang, stdin, copy_in, Some(cpu_set));
    let run = runner
        .run(&req)
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| JudgeError::Retry("go-judge の結果が空".into()))?;
    let result = collect(runner, &run).await;
    for id in run.file_ids.values() {
        runner.delete(id).await;
    }
    result
}

async fn collect(runner: &Runner, run: &RunResult) -> Result<CodeTestResult, JudgeError> {
    let status = status_of(run)?;
    let exceeded: Vec<&str> = run.exceeded_collectors().collect();
    let read = async |name: &str| -> Result<Output, JudgeError> {
        let id = run
            .file_ids
            .get(name)
            .ok_or_else(|| JudgeError::Retry(format!("実行の {name} の fileId が無い")))?;
        let head = runner
            .client()
            .get_file_head(id, OUTPUT_HEAD_BYTES)
            .await
            .map_err(|e| JudgeError::Retry(format!("実行の {name} を読めない: {e}")))?;
        // 上限（64 MiB）を超えたときのファイルは max + 1 バイトなので、元の大きさではない。
        let size = if exceeded.contains(&name) {
            None
        } else {
            head.size
        };
        Ok(Output::from_head(&head.data, size))
    };
    let stdout = read("stdout").await?;
    let stderr = read("stderr").await?;
    Ok(CodeTestResult {
        status,
        stdout,
        stderr,
        exit_code: exit_code(status, run),
        time_ms: i32::try_from(run.judge_time() / 1_000_000).unwrap_or(i32::MAX),
        memory_kb: i32::try_from(run.memory / 1024).unwrap_or(i32::MAX),
    })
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

    fn status_and_exit(name: &str) -> (CodeTestStatus, Option<i32>) {
        let r = fixture(name);
        let s = status_of(&r).unwrap();
        (s, exit_code(s, &r))
    }

    #[test]
    fn status_and_exit_code_from_gojudge() {
        use CodeTestStatus::*;
        assert_eq!(status_and_exit("code_test_both.json"), (OK, Some(0)));
        assert_eq!(status_and_exit("code_test_empty.json"), (OK, Some(0)));
        assert_eq!(status_and_exit("code_test_re.json"), (RE, Some(3)));
        // SIGSEGV（11）は 128 + 11
        assert_eq!(status_and_exit("code_test_signalled.json"), (RE, Some(139)));
        assert_eq!(status_and_exit("code_test_tle.json"), (TLE, None));
        assert_eq!(status_and_exit("code_test_mle.json"), (MLE, None));
        assert_eq!(status_and_exit("code_test_stdout_over.json"), (OLE, None));
        // stderr だけが上限を超えたのは正常終了（stderr は先頭だけ）
        assert_eq!(status_and_exit("code_test_stderr_over.json"), (OK, Some(0)));
    }

    #[test]
    fn over_time_is_tle_even_if_exited_nonzero() {
        let mut r = fixture("code_test_re.json");
        r.run_time = 5_000_000_001;
        let s = status_of(&r).unwrap();
        assert_eq!((s, exit_code(s, &r)), (CodeTestStatus::TLE, None));
        // ちょうど 5 秒は TL 内
        r.run_time = 5_000_000_000;
        assert_eq!(status_of(&r).unwrap(), CodeTestStatus::RE);
    }

    #[test]
    fn gojudge_failure_is_retry() {
        let r = fixture("internal_error.json");
        assert!(matches!(status_of(&r), Err(JudgeError::Retry(_))));
    }

    #[test]
    fn output_within_limit_keeps_all() {
        let o = Output::from_head("あい\n".as_bytes(), Some(7));
        assert_eq!(o.text, "あい\n");
        assert_eq!(o.size, Some(7));
    }

    #[test]
    fn output_is_cut_at_max_chars() {
        // 4 バイトの文字だけでも、読んだバイト数で 100,000 文字に足りる。
        let s = "😀".repeat(OUTPUT_MAX_CHARS + 10);
        let head = &s.as_bytes()[..OUTPUT_HEAD_BYTES as usize];
        let o = Output::from_head(head, Some(s.len() as u64));
        assert_eq!(o.text.chars().count(), OUTPUT_MAX_CHARS);
        assert!(o.text.chars().all(|c| c == '😀'));
        assert_eq!(o.size, Some(4 * (OUTPUT_MAX_CHARS as u64 + 10)));
        // 残りのバイト数は size − 保存した文字列のバイト数
        assert_eq!(o.size.unwrap() - o.text.len() as u64, 40);

        let ascii = "x".repeat(OUTPUT_MAX_CHARS + 1);
        let o = Output::from_head(ascii.as_bytes(), Some(ascii.len() as u64));
        assert_eq!(o.text.len(), OUTPUT_MAX_CHARS);
    }

    #[test]
    fn output_with_invalid_utf8_becomes_replacement() {
        let o = Output::from_head(b"a\xff\xfeb", Some(4));
        assert_eq!(o.text, "a\u{FFFD}\u{FFFD}b");
        assert_eq!(o.size, Some(4));
        // 末尾で文字が切れていても、100,000 文字より先なので捨てられる。
        let mut bytes = "x".repeat(OUTPUT_MAX_CHARS).into_bytes();
        bytes.extend_from_slice(&"あ".as_bytes()[..2]);
        let o = Output::from_head(&bytes, None);
        assert_eq!(o.text, "x".repeat(OUTPUT_MAX_CHARS));
        assert_eq!(o.size, None);
    }

    #[test]
    fn first_chars_counts_chars_not_bytes() {
        assert_eq!(first_chars("あいう", 2), "あい");
        assert_eq!(first_chars("ab", 5), "ab");
        assert_eq!(first_chars("", 0), "");
    }

    #[test]
    fn status_names() {
        use CodeTestStatus::*;
        let names: Vec<_> = [OK, CE, TLE, MLE, OLE, RE, IE]
            .iter()
            .map(|s| s.as_str())
            .collect();
        assert_eq!(names, ["OK", "CE", "TLE", "MLE", "OLE", "RE", "IE"]);
    }
}
