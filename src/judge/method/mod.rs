//! 判定方式（詳細設計 ②-8）: テストケース1件をどう実行し、どう判定するか。
//!
//! 通常の問題は [`Batch`]、インタラクティブの問題（S12）は [`Interactive`]。
//! S10 のコードテストは1回だけ実行するので、ここではなく `judge::code_test`。

mod batch;
mod interactive;

use std::collections::BTreeMap;
use std::path::PathBuf;

pub use batch::Batch;
pub use interactive::{Decision, Interactive, decide};

use super::capture::{Capture, Captured};
use super::runner::{JudgeError, Runner};
use super::status::JudgeStatus;
use crate::gojudge::{CmdFile, RunResult};
use crate::lang::Language;
use crate::lang::request::RunLimits;

/// 判定するケース1件（go-judge から見えるパス）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub testcase_id: i64,
    pub name: String,
    pub input: PathBuf,
    pub answer: PathBuf,
}

/// ケース1件の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaseResult {
    pub status: JudgeStatus,
    /// testcase_results.score（TLE、MLE、OLE、RE は 0、IE は None）
    pub score: Option<i64>,
    /// ms（D4: max(time, runTime)）
    pub time_ms: i32,
    /// KB
    pub memory_kb: i32,
}

impl CaseResult {
    /// 提出の実行結果の時間とメモリを持たせる。
    pub fn from_run(r: &RunResult, status: JudgeStatus, score: Option<i64>) -> Self {
        Self {
            status,
            score,
            time_ms: i32::try_from(r.judge_time() / 1_000_000).unwrap_or(i32::MAX),
            memory_kb: i32::try_from(r.memory / 1024).unwrap_or(i32::MAX),
        }
    }
}

/// ケース1件の結果と、保存するために取り出した出力（デバッグ提出のときだけ）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseOutcome {
    pub result: CaseResult,
    pub outputs: Vec<Captured>,
}

/// 判定方式が使う、提出ごとに共通のもの。
pub struct CaseContext<'a> {
    pub runner: &'a Runner,
    pub lang: &'a Language,
    /// 実行時の copyIn（コンパイルの成果物か、インタプリタ言語のソース）
    pub copy_in: &'a BTreeMap<String, CmdFile>,
    pub limits: RunLimits,
    pub cpu_set: &'a str,
    /// 何を保存するか（S7b）
    pub capture: &'a Capture,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JudgeMethod {
    Batch(Batch),
    Interactive(Interactive),
}

impl JudgeMethod {
    pub async fn execute(
        &self,
        cx: &CaseContext<'_>,
        case: &Case,
    ) -> Result<CaseOutcome, JudgeError> {
        match self {
            Self::Batch(b) => b.execute(cx, case).await,
            Self::Interactive(i) => i.execute(cx, case).await,
        }
    }
}
