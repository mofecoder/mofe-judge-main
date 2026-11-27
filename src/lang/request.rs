//! 言語定義から go-judge の `/run` リクエストを組み立てる（詳細設計 ②-3、②-4）。

use std::collections::BTreeMap;

use super::Language;
use crate::gojudge::{Cmd, CmdFile, Request};

const MS: u64 = 1_000_000;
const SEC: u64 = 1_000 * MS;
const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;

pub const COMPILE_TIME_LIMIT: u64 = 30 * SEC;
pub const COMPILE_MEMORY_LIMIT: u64 = 2 * GIB;
pub const COMPILE_PROC_LIMIT: u64 = 128;
pub const COMPILE_OUTPUT_MAX: u64 = 64 * KIB;

pub const RUN_CPU_EXTRA: u64 = 200 * MS;
pub const RUN_CLOCK_EXTRA: u64 = SEC;
pub const RUN_STDOUT_MAX: u64 = 64 * MIB;
pub const RUN_STDERR_MAX: u64 = 4 * KIB;
/// 今と同じ固定値（1,024,000 KB）
pub const DEFAULT_MEMORY_LIMIT: u64 = 1_024_000 * KIB;

const BASE_ENV: [&str; 2] = ["PATH=/usr/bin:/bin", "HOME=/w"];

/// 既定の env に言語の env を重ねる（同じ KEY は言語側が勝つ）。
pub fn env(lang: &Language) -> Vec<String> {
    let mut out: Vec<String> = BASE_ENV.iter().map(|s| s.to_string()).collect();
    for e in &lang.env {
        let key = e.split('=').next().unwrap_or_default();
        match out.iter_mut().find(|o| o.split('=').next() == Some(key)) {
            Some(slot) => *slot = e.clone(),
            None => out.push(e.clone()),
        }
    }
    out
}

/// template を作業ディレクトリにコピーしてから compile の args を実行する sh のスクリプト。
/// `$0` が template のディレクトリ、`$@` が compile の args。
const WITH_TEMPLATE: &str = r#"cp -a "$0"/. . && exec "$@""#;

/// コンパイルの args。template があれば、サンドボックスの中でそれをコピーしてから実行する
/// （雛形はサンドボックスのイメージの中にあり、worker からは読めないため copyIn できない）。
pub fn compile_args(lang: &Language) -> Option<Vec<String>> {
    let args = lang.compile.clone()?;
    Some(match &lang.template {
        Some(t) => ["/bin/sh", "-c", WITH_TEMPLATE, t]
            .into_iter()
            .map(String::from)
            .chain(args)
            .collect(),
        None => args,
    })
}

/// コンパイルのリクエスト。インタプリタ言語（compile が無い）は None。
pub fn compile(lang: &Language, source: &str, cpu_set: Option<&str>) -> Option<Request> {
    let args = compile_args(lang)?;
    Some(Request {
        cmd: vec![Cmd {
            args,
            env: env(lang),
            files: vec![
                Some(CmdFile::content("")),
                Some(CmdFile::collector("stdout", COMPILE_OUTPUT_MAX)),
                Some(CmdFile::collector("stderr", COMPILE_OUTPUT_MAX)),
            ],
            cpu_limit: COMPILE_TIME_LIMIT,
            clock_limit: COMPILE_TIME_LIMIT,
            memory_limit: COMPILE_MEMORY_LIMIT,
            stack_limit: COMPILE_MEMORY_LIMIT,
            proc_limit: COMPILE_PROC_LIMIT,
            cpu_set_limit: cpu_set.map(str::to_string),
            copy_in: BTreeMap::from([(lang.source.clone(), CmdFile::content(source))]),
            copy_out: vec!["stdout".into(), "stderr".into()],
            copy_out_cached: lang.artifacts.clone(),
        }],
        ..Default::default()
    })
}

/// 実行の制限値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunLimits {
    /// 問題の TL（ms）
    pub time_limit_ms: u64,
    /// バイト
    pub memory_limit: u64,
}

/// 実行時に copyIn するもの: コンパイル言語は成果物の fileId、インタプリタ言語はソース。
pub fn run_copy_in(
    lang: &Language,
    source: &str,
    artifact_ids: &BTreeMap<String, String>,
) -> BTreeMap<String, CmdFile> {
    if lang.compile.is_some() {
        artifact_ids
            .iter()
            .map(|(name, id)| (name.clone(), CmdFile::file_id(id)))
            .collect()
    } else {
        BTreeMap::from([(lang.source.clone(), CmdFile::content(source))])
    }
}

/// テストケース1件の実行のリクエスト。stdout は copyOutCached で受け取る。
pub fn run(
    lang: &Language,
    stdin: CmdFile,
    copy_in: BTreeMap<String, CmdFile>,
    limits: RunLimits,
    cpu_set: Option<&str>,
) -> Request {
    let tl = limits.time_limit_ms * MS;
    Request {
        cmd: vec![Cmd {
            args: lang.run.clone().unwrap_or_default(),
            env: env(lang),
            files: vec![
                Some(stdin),
                Some(CmdFile::collector("stdout", RUN_STDOUT_MAX)),
                Some(CmdFile::collector("stderr", RUN_STDERR_MAX)),
            ],
            cpu_limit: tl + RUN_CPU_EXTRA,
            clock_limit: tl + RUN_CLOCK_EXTRA,
            memory_limit: limits.memory_limit,
            stack_limit: limits.memory_limit,
            proc_limit: lang.proc_limit(),
            cpu_set_limit: cpu_set.map(str::to_string),
            copy_in,
            copy_out: vec!["stderr".into()],
            copy_out_cached: vec!["stdout".into()],
        }],
        ..Default::default()
    }
}
