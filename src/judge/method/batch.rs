//! 通常の問題: 実行して、正常に終われば checker にかける。

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::{Case, CaseContext, CaseResult};
use crate::gojudge::CmdFile;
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
    ) -> Result<CaseResult, JudgeError> {
        let req = request::run(
            cx.lang,
            CmdFile::src(case.input.to_string_lossy()),
            cx.copy_in.clone(),
            cx.limits,
            Some(cx.cpu_set),
        );
        let run = cx
            .runner
            .run(&req)
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| JudgeError::Retry("go-judge の結果が空".into()))?;
        let stdout_id = run.file_ids.get("stdout").cloned();
        let result = self.judge(cx, case, &run, stdout_id.as_deref()).await;
        if let Some(id) = &stdout_id {
            cx.runner.delete(id).await;
        }
        result
    }

    async fn judge(
        &self,
        cx: &CaseContext<'_>,
        case: &Case,
        run: &crate::gojudge::RunResult,
        stdout_id: Option<&str>,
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
