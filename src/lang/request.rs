//! 言語定義から go-judge の `/run` リクエストを組み立てる。

use std::collections::BTreeMap;

use super::{Language, Testlib, template};
use crate::gojudge::{Cmd, CmdFile, PipeMap, Request};

const MS: u64 = 1_000_000;
const SEC: u64 = 1_000 * MS;
const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;

pub const COMPILE_TIME_LIMIT: u64 = 30 * SEC;
pub const COMPILE_MEMORY_LIMIT: u64 = 2 * GIB;
pub const COMPILE_PROC_LIMIT: u64 = 128;
/// コンパイラの stdout と stderr（パイプで読み、超えたぶんは捨てる）。
pub const COMPILE_OUTPUT_MAX: u64 = 64 * KIB;

pub const RUN_CPU_EXTRA: u64 = 200 * MS;
pub const RUN_CLOCK_EXTRA: u64 = SEC;
pub const RUN_STDOUT_MAX: u64 = 64 * MIB;
/// 実行の stderr（結果の判定には使わない。パイプで読み、超えたぶんは捨てる）。
pub const RUN_STDERR_MAX: u64 = 4 * KIB;
/// 提出とコードテストのメモリの上限（1,024,000 KB）
pub const DEFAULT_MEMORY_LIMIT: u64 = 1_024_000 * KIB;

/// 問題のメモリ上限（`problems.execution_memory_limit`、MB）の範囲と刻みと既定値。
/// backend（Rails の検証、Nuxt の入力）と同じ値にする。
pub const MEMORY_LIMIT_MB_MIN: i32 = 512;
pub const MEMORY_LIMIT_MB_MAX: i32 = 3072;
pub const MEMORY_LIMIT_MB_STEP: i32 = 128;
pub const MEMORY_LIMIT_MB_DEFAULT: i32 = 1024;

/// `problems.execution_memory_limit`（MB）を実行のメモリ上限（バイト）にする。既定の 1024 は
/// 互換性のため従来の [`DEFAULT_MEMORY_LIMIT`]（1,024,000 KiB）、ほかは MB × 1 MiB。
/// 範囲外と刻み違反は None（問題の設定の異常。呼び出し側が IE にする）。
pub fn memory_limit_from_mb(mb: i32) -> Option<u64> {
    if mb == MEMORY_LIMIT_MB_DEFAULT {
        return Some(DEFAULT_MEMORY_LIMIT);
    }
    if !(MEMORY_LIMIT_MB_MIN..=MEMORY_LIMIT_MB_MAX).contains(&mb) || mb % MEMORY_LIMIT_MB_STEP != 0
    {
        return None;
    }
    Some(u64::try_from(mb).ok()? * MIB)
}

const BASE_ENV: [&str; 2] = ["PATH=/usr/bin:/bin", "HOME=/w"];

/// デフォルトの env に言語の env を重ねる（同じ KEY は言語側が勝つ）。コンパイルに使う。
pub fn env(lang: &Language) -> Vec<String> {
    merge_env(&lang.env)
}

/// 実行の env: デフォルト → 言語の env → run_env（プレースホルダーを展開する）の順に重ねる
/// （同じ KEY は後のものが勝つ）。`memory_limit` はバイト。
pub fn run_env(lang: &Language, memory_limit: u64) -> Vec<String> {
    let extra: Vec<String> = lang
        .env
        .iter()
        .cloned()
        .chain(
            lang.run_env
                .iter()
                .map(|e| template::expand(e, memory_limit)),
        )
        .collect();
    merge_env(&extra)
}

/// 実行の args（プレースホルダーを展開する）。`memory_limit` はバイト。
pub fn run_args(lang: &Language, memory_limit: u64) -> Vec<String> {
    lang.run
        .iter()
        .flatten()
        .map(|a| template::expand(a, memory_limit))
        .collect()
}

/// デフォルトの env に `extra` を重ねる（同じ KEY は `extra` が勝つ）。
pub fn merge_env(extra: &[String]) -> Vec<String> {
    let mut out: Vec<String> = BASE_ENV.iter().map(ToString::to_string).collect();
    for e in extra {
        let key = e.split('=').next().unwrap_or_default();
        match out.iter_mut().find(|o| o.split('=').next() == Some(key)) {
            Some(slot) => slot.clone_from(e),
            None => out.push(e.clone()),
        }
    }
    out
}

/// template を作業ディレクトリにコピーしてから compile の args を実行する sh のスクリプト。
/// `$0` が template のディレクトリ、`$@` が compile の args。
const WITH_TEMPLATE: &str = r#"cp -a "$0"/. . && exec "$@""#;

/// コンパイルの args。template があれば、サンドボックスの中でそれをコピーしてから実行する
/// （テンプレートはサンドボックスのイメージの中にあり、worker からは読めないため copyIn できない）。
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
///
/// `cores` は実際に使えるコアの数（`cpu_set` のコア数）。CPU 時間は全コアの合計なので、
/// cpuLimit を `COMPILE_TIME_LIMIT × cores` にする。wall 時間（clockLimit）は cores によらない。
pub fn compile(
    lang: &Language,
    source: &str,
    cpu_set: Option<&str>,
    cores: u32,
) -> Option<Request> {
    let args = compile_args(lang)?;
    Some(Request {
        cmd: vec![Cmd {
            args,
            env: env(lang),
            files: vec![
                Some(CmdFile::content("")),
                Some(CmdFile::pipe_collector("stdout", COMPILE_OUTPUT_MAX)),
                Some(CmdFile::pipe_collector("stderr", COMPILE_OUTPUT_MAX)),
            ],
            cpu_limit: COMPILE_TIME_LIMIT * u64::from(cores.max(1)),
            clock_limit: COMPILE_TIME_LIMIT,
            memory_limit: COMPILE_MEMORY_LIMIT,
            stack_limit: COMPILE_MEMORY_LIMIT,
            proc_limit: COMPILE_PROC_LIMIT,
            cpu_set_limit: cpu_set.map(str::to_string),
            copy_in: BTreeMap::from([(lang.source.clone(), CmdFile::content(source))]),
            copy_out: vec!["stdout".into(), "stderr".into()],
            copy_out_cached: lang.artifacts.clone(),
            copy_out_max: None,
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
/// args と run_env のプレースホルダーは `limits.memory_limit` で展開する（コードテスト、インタラクティブ、
/// smoke、起動ベンチもこれを通る）。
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
            args: run_args(lang, limits.memory_limit),
            env: run_env(lang, limits.memory_limit),
            files: vec![
                Some(stdin),
                Some(CmdFile::collector("stdout", RUN_STDOUT_MAX)),
                Some(CmdFile::pipe_collector("stderr", RUN_STDERR_MAX)),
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
            copy_out_max: None,
        }],
        ..Default::default()
    }
}

/// コードテストの制限。TL 5 秒（cpuLimit 5.2 秒、clockLimit 6 秒）、メモリは提出と同じ。
pub const CODE_TEST_LIMITS: RunLimits = RunLimits {
    time_limit_ms: 5_000,
    memory_limit: DEFAULT_MEMORY_LIMIT,
};
/// コードテストの stderr（`pipe: true` で copyOutCached。メモリに数えられない。gojudge-facts.md の「コードテストの出力」）。
pub const CODE_TEST_STDERR_MAX: u64 = RUN_STDOUT_MAX;

/// コードテストの実行のリクエスト。stdin は `content`、stdout と stderr はどちらも
/// copyOutCached で受け取り、先頭だけ `GET /file` で読む（元の大きさは Content-Length）。
pub fn code_test_run(
    lang: &Language,
    stdin: &str,
    copy_in: BTreeMap<String, CmdFile>,
    cpu_set: Option<&str>,
) -> Request {
    let mut req = run(
        lang,
        CmdFile::content(stdin),
        copy_in,
        CODE_TEST_LIMITS,
        cpu_set,
    );
    let cmd = &mut req.cmd[0];
    cmd.files[2] = Some(CmdFile::pipe_collector("stderr", CODE_TEST_STDERR_MAX));
    cmd.copy_out = vec![];
    cmd.copy_out_cached = vec!["stdout".into(), "stderr".into()];
    req
}

/// 実行のリクエストの、提出（cmd 0）の stderr の上限を変える（デバッグ提出で `user_stderr` を
/// 保存するとき）。インタラクティブの interactor（cmd 1）は変えない。
pub fn with_stderr_max(mut req: Request, max: u64) -> Request {
    if let Some(cmd) = req.cmd.first_mut() {
        for f in cmd.files.iter_mut().flatten() {
            if let CmdFile::Collector { name, max: m, .. } = f
                && name == "stderr"
            {
                *m = max;
            }
        }
    }
    req
}

pub const PROGRAM_CPU_LIMIT: u64 = 10 * SEC;
pub const PROGRAM_CLOCK_LIMIT: u64 = 20 * SEC;
pub const PROGRAM_MEMORY_LIMIT: u64 = GIB;
pub const PROGRAM_PROC_LIMIT: u64 = 1;
/// checker の stdout（`MofeJudge::Score` を確実に読むため 64 KB）と stderr。
pub const PROGRAM_OUTPUT_MAX: u64 = 64 * KIB;

/// 判定用プログラム（checker）を `./<name> in.txt out.txt ans.txt` で動かすリクエスト。
/// `copy_in` には判定用プログラム本体と in.txt、out.txt、ans.txt を入れる。
pub fn program_run(
    name: &str,
    copy_in: BTreeMap<String, CmdFile>,
    cpu_set: Option<&str>,
) -> Request {
    Request {
        cmd: vec![Cmd {
            args: vec![
                format!("./{name}"),
                "in.txt".into(),
                "out.txt".into(),
                "ans.txt".into(),
            ],
            env: merge_env(&[]),
            files: vec![
                Some(CmdFile::content("")),
                Some(CmdFile::collector("stdout", PROGRAM_OUTPUT_MAX)),
                Some(CmdFile::collector("stderr", PROGRAM_OUTPUT_MAX)),
            ],
            cpu_limit: PROGRAM_CPU_LIMIT,
            clock_limit: PROGRAM_CLOCK_LIMIT,
            memory_limit: PROGRAM_MEMORY_LIMIT,
            stack_limit: PROGRAM_MEMORY_LIMIT,
            proc_limit: PROGRAM_PROC_LIMIT,
            cpu_set_limit: cpu_set.map(str::to_string),
            copy_in,
            copy_out: vec!["stdout".into(), "stderr".into()],
            copy_out_cached: vec![],
            copy_out_max: None,
        }],
        ..Default::default()
    }
}

/// copyIn で置く interactor のファイル名。
pub const INTERACTOR: &str = "interactor";
/// interactor の tout（out.txt。testlib の 2 番目の引数）の上限。`MofeJudge::Score` と
/// `MofeJudge::Status` を読むためのもの。超えると interactor の失敗（IE）にする。
pub const TOUT_MAX: u64 = PROGRAM_OUTPUT_MAX;
/// interactor の tout のファイル名。
pub const TOUT: &str = "out.txt";

/// インタラクティブのテストケース1件のリクエスト。cmd 0 が提出、cmd 1 が interactor
/// （`./interactor in.txt out.txt ans.txt`）で、提出の stdout と interactor の stdin、interactor の
/// stdout と提出の stdin をパイプでつなぐ。
///
/// - 提出: 制限は [`run`] と同じ。stdin と stdout はパイプなので `files` は null、stderr は
///   `pipe: true` の collector（4 KiB）。
/// - interactor: 制限は [`program_run`] と同じ。stderr は collector（64 KiB）、tout は
///   `copyOut: ["out.txt?"]`（作らなくてもよい）で [`TOUT_MAX`] まで。
/// - `interactor_copy_in` には interactor 本体（[`INTERACTOR`]）と in.txt、ans.txt を入れる。
pub fn interactive_run(
    lang: &Language,
    copy_in: BTreeMap<String, CmdFile>,
    limits: RunLimits,
    user_cpu: Option<&str>,
    interactor_copy_in: BTreeMap<String, CmdFile>,
    interactor_cpu: Option<&str>,
) -> Request {
    let mut user = run(lang, CmdFile::content(""), copy_in, limits, user_cpu)
        .cmd
        .remove(0);
    user.files = vec![
        None,
        None,
        Some(CmdFile::pipe_collector("stderr", RUN_STDERR_MAX)),
    ];
    user.copy_out = vec!["stderr".into()];
    user.copy_out_cached = vec![];
    let mut interactor = program_run(INTERACTOR, interactor_copy_in, interactor_cpu)
        .cmd
        .remove(0);
    interactor.files = vec![
        None,
        None,
        Some(CmdFile::collector("stderr", PROGRAM_OUTPUT_MAX)),
    ];
    interactor.copy_out = vec!["stderr".into(), format!("{TOUT}?")];
    interactor.copy_out_max = Some(TOUT_MAX);
    Request {
        cmd: vec![user, interactor],
        pipe_mapping: vec![
            PipeMap::stdout_to_stdin(0, 1),
            PipeMap::stdout_to_stdin(1, 0),
        ],
    }
}

/// 判定用プログラムのコンパイル（languages.toml の `[testlib]`）。成果物は copyOutCached。
pub fn program_compile(testlib: &Testlib, source: &str, cpu_set: Option<&str>) -> Request {
    Request {
        cmd: vec![Cmd {
            args: testlib.compile.clone(),
            env: merge_env(&testlib.env),
            files: vec![
                Some(CmdFile::content("")),
                Some(CmdFile::pipe_collector("stdout", COMPILE_OUTPUT_MAX)),
                Some(CmdFile::pipe_collector("stderr", COMPILE_OUTPUT_MAX)),
            ],
            cpu_limit: COMPILE_TIME_LIMIT,
            clock_limit: COMPILE_TIME_LIMIT,
            memory_limit: COMPILE_MEMORY_LIMIT,
            stack_limit: COMPILE_MEMORY_LIMIT,
            proc_limit: COMPILE_PROC_LIMIT,
            cpu_set_limit: cpu_set.map(str::to_string),
            copy_in: BTreeMap::from([(testlib.source.clone(), CmdFile::content(source))]),
            copy_out: vec!["stdout".into(), "stderr".into()],
            copy_out_cached: vec![testlib.artifact.clone()],
            copy_out_max: None,
        }],
        ..Default::default()
    }
}

/// コンパイラのバージョンを出すリクエスト（`[testlib] version`）。
pub fn program_version(testlib: &Testlib, cpu_set: Option<&str>) -> Request {
    let mut req = program_compile(testlib, "", cpu_set);
    let cmd = &mut req.cmd[0];
    cmd.args.clone_from(&testlib.version);
    cmd.copy_in.clear();
    cmd.copy_out_cached.clear();
    cmd.cpu_limit = 10 * SEC;
    cmd.clock_limit = 10 * SEC;
    req
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_limit_from_mb_accepts_only_allowed_values() {
        assert_eq!(memory_limit_from_mb(512), Some(512 * MIB));
        assert_eq!(memory_limit_from_mb(1024), Some(DEFAULT_MEMORY_LIMIT));
        assert_eq!(memory_limit_from_mb(1024), Some(1_048_576_000));
        assert_eq!(memory_limit_from_mb(640), Some(640 * MIB));
        assert_eq!(memory_limit_from_mb(3072), Some(3072 * MIB));
        for bad in [511, 3200, 1000, 0, -1024, 384, 3073, i32::MAX, i32::MIN] {
            assert_eq!(memory_limit_from_mb(bad), None, "{bad}");
        }
    }
}
