//! 通常の問題: 実行して、正常に終われば checker にかける。

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::{Case, CaseContext, CaseOutcome, CaseResult};
use crate::gojudge::{CmdFile, RunResult};
use crate::judge::capture::{Captured, Stream};
use crate::judge::runner::JudgeError;
use crate::judge::status::{JudgeStatus, ProgramOutcome, RunOutcome, program_outcome, run_outcome};
use crate::judge::testlib;
use crate::lang::request;

/// copyIn で置く checker のファイル名。
const CHECKER: &str = "checker";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    /// コンパイル済みの checker（go-judge から見えるパス）
    pub checker: PathBuf,
}

impl Batch {
    pub async fn execute(
        &self,
        cx: &CaseContext<'_>,
        case: &Case,
    ) -> Result<CaseOutcome, JudgeError> {
        let mut req = request::run(
            cx.lang,
            CmdFile::src(case.input.to_string_lossy()),
            cx.copy_in.clone(),
            cx.limits,
            Some(cx.cpu_set),
        );
        // user_stderr を保存するときだけ、stderr の上限を保存の上限まで上げる（全提出の上限は変えない）。
        if cx.capture.wants(Stream::UserStderr) {
            req = request::with_stderr_max(req, cx.capture.max_bytes());
        }
        let run = cx
            .runner
            .run(&req)
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| JudgeError::Retry("go-judge の結果が空".into()))?;
        let stdout_id = run.file_ids.get("stdout").cloned();
        let mut outputs = Vec::new();
        let result = self
            .judge(cx, case, &run, stdout_id.as_deref(), &mut outputs)
            .await;
        // 保存は判定に影響させない（取り出せなくても status は同じ）。fileId を消す前に読む。
        if result.is_ok() {
            capture_user(cx, &run, stdout_id.as_deref(), &mut outputs).await;
        }
        if let Some(id) = &stdout_id {
            cx.runner.delete(id).await;
        }
        let result = result?;
        outputs.sort_by_key(|c| c.stream);
        Ok(CaseOutcome { result, outputs })
    }

    async fn judge(
        &self,
        cx: &CaseContext<'_>,
        case: &Case,
        run: &RunResult,
        stdout_id: Option<&str>,
        outputs: &mut Vec<Captured>,
    ) -> Result<CaseResult, JudgeError> {
        match run_outcome(run, cx.limits) {
            RunOutcome::Final(status) => Ok(CaseResult::from_run(run, status, Some(0))),
            RunOutcome::Retry(m) => Err(JudgeError::Retry(m)),
            RunOutcome::ToJudge => {
                let stdout_id = stdout_id
                    .ok_or_else(|| JudgeError::Retry("実行の stdout の fileId が無い".into()))?;
                let copy_in = BTreeMap::from([
                    (
                        CHECKER.to_string(),
                        CmdFile::src(self.checker.to_string_lossy()),
                    ),
                    (
                        "in.txt".to_string(),
                        CmdFile::src(case.input.to_string_lossy()),
                    ),
                    (
                        "ans.txt".to_string(),
                        CmdFile::src(case.answer.to_string_lossy()),
                    ),
                    ("out.txt".to_string(), CmdFile::file_id(stdout_id)),
                ]);
                let req = request::program_run(CHECKER, copy_in, Some(cx.cpu_set));
                let checker = cx
                    .runner
                    .run(&req)
                    .await?
                    .into_iter()
                    .next()
                    .ok_or_else(|| JudgeError::Retry("go-judge の結果が空".into()))?;
                capture_program(
                    cx,
                    &checker,
                    [Stream::CheckerStdout, Stream::CheckerStderr],
                    outputs,
                );
                let get = |k: &str| checker.files.get(k).map(String::as_str).unwrap_or_default();
                match program_outcome(&checker) {
                    ProgramOutcome::Parse => {
                        let v =
                            testlib::interpret(checker.exit_status, get("stdout"), get("stderr"));
                        if v.status == JudgeStatus::IE {
                            tracing::error!(
                                testcase = case.name,
                                stderr = get("stderr"),
                                "checker が失敗した（終了コード 3）"
                            );
                            return Ok(CaseResult::from_run(run, JudgeStatus::IE, None));
                        }
                        Ok(CaseResult::from_run(run, v.status, v.score))
                    }
                    ProgramOutcome::IE(m) => {
                        tracing::error!(testcase = case.name, stderr = get("stderr"), "{m}");
                        Ok(CaseResult::from_run(run, JudgeStatus::IE, None))
                    }
                    ProgramOutcome::Retry(m) => Err(JudgeError::Retry(m)),
                }
            }
        }
    }
}

/// 提出の stdout（go-judge の file から先頭だけ読む）と stderr（copyOut で受け取ったもの）。
async fn capture_user(
    cx: &CaseContext<'_>,
    run: &RunResult,
    stdout_id: Option<&str>,
    outputs: &mut Vec<Captured>,
) {
    let max = cx.capture.max_bytes();
    let exceeded: Vec<&str> = run.exceeded_collectors().collect();
    if cx.capture.wants(Stream::UserStdout) {
        let c = match stdout_id {
            Some(id) => match cx.runner.client().get_file_head(id, max).await {
                Ok(head) => Captured {
                    stream: Stream::UserStdout,
                    data: Some(head.data),
                    // 上限（64 MiB）を超えたときのファイルは max + 1 バイトなので、元の大きさではない。
                    size: if exceeded.contains(&"stdout") {
                        None
                    } else {
                        head.size
                    },
                    truncated: head.truncated || exceeded.contains(&"stdout"),
                },
                Err(e) => {
                    tracing::warn!("提出の stdout を読めない（保存しない）: {e}");
                    Captured::failed(Stream::UserStdout)
                }
            },
            None => Captured::failed(Stream::UserStdout),
        };
        outputs.push(c);
    }
    if cx.capture.wants(Stream::UserStderr) {
        outputs.push(match run.files.get("stderr") {
            Some(text) => {
                Captured::from_text(Stream::UserStderr, text, exceeded.contains(&"stderr"), max)
            }
            None => Captured::failed(Stream::UserStderr),
        });
    }
}

/// 判定用プログラム（checker、S12 の interactor）の stdout と stderr（copyOut で受け取ったもの）。
fn capture_program(
    cx: &CaseContext<'_>,
    r: &RunResult,
    [stdout, stderr]: [Stream; 2],
    outputs: &mut Vec<Captured>,
) {
    let exceeded: Vec<&str> = r.exceeded_collectors().collect();
    for (stream, name) in [(stdout, "stdout"), (stderr, "stderr")] {
        if !cx.capture.wants(stream) {
            continue;
        }
        outputs.push(match r.files.get(name) {
            Some(text) => Captured::from_text(
                stream,
                text,
                exceeded.contains(&name),
                cx.capture.max_bytes(),
            ),
            None => Captured::failed(stream),
        });
    }
}
