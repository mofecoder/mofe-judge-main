//! smoke: `tests/smoke/<key>/` のケースを go-judge で compile → run し、期待出力と比べる。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::gojudge::{Client, CmdFile, RunResult, Status};
use crate::lang::{Language, LanguagesFile, request};

pub const CASES: [&str; 4] = ["hello", "stdin", "recursion", "threads"];
/// 実行時のヒープの上限を測るケース（`tests/smoke/<key>/heap.<ext>` がある言語だけ）。
pub const HEAP_CASE: &str = "heap";
const TIME_LIMIT_MS: u64 = 2000;

/// `smoke` サブコマンドの引数。
#[derive(Debug, Clone, clap::Args)]
pub struct Options {
    /// go-judge の URL
    #[arg(long, default_value = "http://localhost:5050")]
    pub gojudge: String,
    /// go-judge の auth token
    #[arg(long, env = "MOFE_GOJUDGE_AUTH_TOKEN")]
    pub auth_token: Option<String>,
    #[arg(long, default_value = "languages.toml")]
    pub languages: PathBuf,
    #[arg(long = "cases", value_name = "CASES", default_value = "tests/smoke")]
    pub cases_dir: PathBuf,
    /// 対象の言語（key か alias、カンマ区切り）
    #[arg(
        long = "lang",
        value_name = "LANG",
        value_delimiter = ',',
        required_unless_present = "all",
        conflicts_with = "all"
    )]
    pub keys: Vec<String>,
    /// active な言語すべて
    #[arg(long)]
    pub all: bool,
    /// コンパイラ・インタプリタが無い言語は SKIP にする
    #[arg(long)]
    pub available_only: bool,
    /// cpuSetLimit（例: 0、2-3）
    #[arg(long, default_value = "0")]
    pub cpu: Option<String>,
    /// heap ケースを流す問題のメモリ上限（MB、カンマ区切り。problems.execution_memory_limit の値）
    #[arg(long, value_delimiter = ',', default_value = "512,1024,3072")]
    pub memory_mib: Vec<i32>,
}

/// smoke の表の1行。
#[derive(Debug)]
pub struct Row {
    pub lang: String,
    pub case: String,
    pub status: String,
    pub time_ns: Option<u64>,
    pub run_time_ns: Option<u64>,
    pub result: SmokeResult,
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmokeResult {
    Ok,
    Ng,
    Skip,
}

/// smoke を実行して表を出す。全件 OK（または SKIP）なら true。
pub async fn run(opts: &Options) -> Result<bool> {
    let file = LanguagesFile::load_checked(&opts.languages)?;
    let langs: Vec<&Language> = if opts.keys.is_empty() {
        file.languages.iter().filter(|l| l.active).collect()
    } else {
        opts.keys
            .iter()
            .map(|k| {
                file.find(k)
                    .with_context(|| format!("言語 `{k}` がありません"))
            })
            .collect::<Result<_>>()?
    };
    let client = Client::new(&opts.gojudge, opts.auth_token.clone());
    let mut rows = Vec::new();
    let mut created = Vec::new();
    for lang in langs {
        smoke_language(&client, opts, lang, &mut rows, &mut created).await?;
    }
    for id in created {
        if let Err(e) = client.delete_file(&id).await {
            tracing::warn!("fileId {id} を消せません: {e}");
        }
    }
    print_table(&rows);
    Ok(rows.iter().all(|r| r.result != SmokeResult::Ng))
}

fn is_missing_command(r: &RunResult) -> bool {
    r.status == Status::InternalError && r.error.as_deref().is_some_and(|e| e.contains("execve"))
}

fn ext(lang: &Language) -> &str {
    Path::new(&lang.source)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
}

fn ms(ns: Option<u64>) -> String {
    ns.map(|n| format!("{:.1} ms", n as f64 / 1e6))
        .unwrap_or_else(|| "-".into())
}

/// コンパイルの結果。
enum Compiled {
    /// 実行の copyIn
    Run(BTreeMap<String, CmdFile>),
    /// コンパイラが無い（`--available-only` のとき）
    Missing(RunResult),
    /// コンパイルに失敗した（備考）
    Failed(RunResult, String),
}

async fn compile(
    client: &Client,
    opts: &Options,
    lang: &Language,
    source: &str,
    created: &mut Vec<String>,
) -> Result<Compiled> {
    let Some(req) = request::compile(lang, source, opts.cpu.as_deref(), lang.compile_cores())
    else {
        return Ok(Compiled::Run(request::run_copy_in(
            lang,
            source,
            &BTreeMap::new(),
        )));
    };
    let r = client.run(&req).await?.remove(0);
    created.extend(r.file_ids.values().cloned());
    if opts.available_only && is_missing_command(&r) {
        return Ok(Compiled::Missing(r));
    }
    if r.status != Status::Accepted || r.file_ids.len() != lang.artifacts.len() {
        let msg = format!(
            "{}{}",
            r.files.get("stderr").map(String::as_str).unwrap_or(""),
            r.error.as_deref().unwrap_or("")
        );
        let note = format!("compile: {}", first_line(&msg));
        return Ok(Compiled::Failed(r, note));
    }
    Ok(Compiled::Run(request::run_copy_in(
        lang,
        source,
        &r.file_ids,
    )))
}

/// 1回の実行の結果と stdout。
async fn run_once(
    client: &Client,
    opts: &Options,
    lang: &Language,
    stdin: &str,
    copy_in: &BTreeMap<String, CmdFile>,
    memory_limit: u64,
    created: &mut Vec<String>,
) -> Result<(RunResult, String)> {
    let req = request::run(
        lang,
        CmdFile::content(stdin),
        copy_in.clone(),
        request::RunLimits {
            time_limit_ms: TIME_LIMIT_MS,
            memory_limit,
        },
        opts.cpu.as_deref(),
    );
    let r = client.run(&req).await?.remove(0);
    created.extend(r.file_ids.values().cloned());
    let stdout = match r.file_ids.get("stdout") {
        Some(id) => String::from_utf8_lossy(&client.get_file(id).await?).into_owned(),
        None => String::new(),
    };
    Ok((r, stdout))
}

/// 実行の結果を期待出力と比べる。
fn judge_output(r: &RunResult, stdout: &str, expected: &str) -> (SmokeResult, String) {
    if r.status != Status::Accepted {
        let detail = r
            .error
            .clone()
            .or_else(|| r.files.get("stderr").cloned())
            .unwrap_or_default();
        (
            SmokeResult::Ng,
            format!("exit {}: {}", r.exit_status, first_line(&detail)),
        )
    } else if stdout.trim_end() != expected.trim_end() {
        (
            SmokeResult::Ng,
            format!("出力が違う: {:?}", first_line(stdout)),
        )
    } else {
        (SmokeResult::Ok, String::new())
    }
}

async fn smoke_language(
    client: &Client,
    opts: &Options,
    lang: &Language,
    rows: &mut Vec<Row>,
    created: &mut Vec<String>,
) -> Result<()> {
    let dir = opts.cases_dir.join(&lang.key);
    let mut row = |case: &str, r: Option<&RunResult>, result, note: String| {
        rows.push(Row {
            lang: lang.key.clone(),
            case: case.to_string(),
            status: r
                .map(|r| r.status.to_string())
                .unwrap_or_else(|| "-".into()),
            time_ns: r.map(|r| r.time),
            run_time_ns: r.map(|r| r.run_time),
            result,
            note,
        })
    };
    for case in CASES {
        let src_path = dir.join(format!("{case}.{}", ext(lang)));
        let source = std::fs::read_to_string(&src_path)
            .with_context(|| format!("{} がありません", src_path.display()))?;
        let stdin = std::fs::read_to_string(dir.join(format!("{case}.in"))).unwrap_or_default();
        let expected = std::fs::read_to_string(dir.join(format!("{case}.out")))
            .with_context(|| format!("{}/{case}.out がありません", dir.display()))?;

        let copy_in = match compile(client, opts, lang, &source, created).await? {
            Compiled::Run(c) => c,
            Compiled::Missing(r) => {
                row(
                    "(all)",
                    Some(&r),
                    SmokeResult::Skip,
                    "コンパイラが無い".into(),
                );
                return Ok(());
            }
            Compiled::Failed(r, note) => {
                row(case, Some(&r), SmokeResult::Ng, note);
                continue;
            }
        };
        let (r, stdout) = run_once(
            client,
            opts,
            lang,
            &stdin,
            &copy_in,
            request::DEFAULT_MEMORY_LIMIT,
            created,
        )
        .await?;
        if opts.available_only && lang.compile.is_none() && is_missing_command(&r) {
            row(
                "(all)",
                Some(&r),
                SmokeResult::Skip,
                "インタプリタが無い".into(),
            );
            return Ok(());
        }
        let (result, note) = judge_output(&r, &stdout, &expected);
        row(case, Some(&r), result, note);
    }

    // heap: 実行時のヒープの上限が問題のメモリ上限に追従するか（`heap.<ext>` がある言語だけ）。
    // stdin にメモリ上限のバイト数を渡し、プログラムが実効ヒープを測って範囲内なら `OK`、外なら `NG <値>` を出す。
    let src_path = dir.join(format!("{HEAP_CASE}.{}", ext(lang)));
    let source = match std::fs::read_to_string(&src_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => {
            return Err(e).with_context(|| format!("{} を読めません", src_path.display()));
        }
    };
    let copy_in = match compile(client, opts, lang, &source, created).await? {
        Compiled::Run(c) => c,
        Compiled::Missing(_) => return Ok(()),
        Compiled::Failed(r, note) => {
            row(HEAP_CASE, Some(&r), SmokeResult::Ng, note);
            return Ok(());
        }
    };
    for &mb in &opts.memory_mib {
        let case = format!("{HEAP_CASE}@{mb}");
        let Some(limit) = request::memory_limit_from_mb(mb) else {
            row(
                &case,
                None,
                SmokeResult::Ng,
                format!("--memory-mib {mb} は問題のメモリ上限として使えない"),
            );
            continue;
        };
        let (r, stdout) = run_once(
            client,
            opts,
            lang,
            &format!("{limit}\n"),
            &copy_in,
            limit,
            created,
        )
        .await?;
        let (result, note) = judge_heap(&r, &stdout, limit);
        row(&case, Some(&r), result, note);
    }
    Ok(())
}

/// heap ケースの出力（`OK <バイト数>` か `NG <バイト数>`）を読み、実測値を備考に出す。
fn judge_heap(r: &RunResult, stdout: &str, limit: u64) -> (SmokeResult, String) {
    if r.status != Status::Accepted {
        return judge_output(r, stdout, "");
    }
    let line = first_line(stdout);
    let parsed = line
        .split_once(' ')
        .and_then(|(v, n)| Some((v, n.trim().parse::<u64>().ok()?)));
    let Some((verdict, bytes)) = parsed.filter(|(v, _)| *v == "OK" || *v == "NG") else {
        return (SmokeResult::Ng, format!("出力が違う: {line:?}"));
    };
    let result = if verdict == "OK" {
        SmokeResult::Ok
    } else {
        SmokeResult::Ng
    };
    (result, heap_note(bytes, limit))
}

/// 実効ヒープの備考（バイト数、MiB、上限に対する割合）。
fn heap_note(bytes: u64, limit: u64) -> String {
    format!(
        "{bytes} B（{:.1} MiB、上限の {:.1}%）",
        bytes as f64 / (1024.0 * 1024.0),
        bytes as f64 * 100.0 / limit as f64
    )
}

fn first_line(s: &str) -> &str {
    s.lines().find(|l| !l.trim().is_empty()).unwrap_or("")
}

fn print_table(rows: &[Row]) {
    println!(
        "{:<10} {:<10} {:<22} {:>12} {:>12}  {:<4} 備考",
        "言語", "ケース", "status", "time", "runTime", "結果"
    );
    for r in rows {
        let v = match r.result {
            SmokeResult::Ok => "OK",
            SmokeResult::Ng => "NG",
            SmokeResult::Skip => "SKIP",
        };
        println!(
            "{:<10} {:<10} {:<22} {:>12} {:>12}  {:<4} {}",
            r.lang,
            r.case,
            r.status,
            ms(r.time_ns),
            ms(r.run_time_ns),
            v,
            r.note
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepted() -> RunResult {
        serde_json::from_value(serde_json::json!({
            "status": "Accepted", "exitStatus": 0, "time": 1, "memory": 1, "runTime": 1
        }))
        .unwrap()
    }

    #[test]
    fn heap_output_keeps_measured_value() {
        let limit = 1024 * 1024 * 1024;
        let (r, note) = judge_heap(&accepted(), "OK 1020054528\n", limit);
        assert_eq!(r, SmokeResult::Ok);
        assert_eq!(note, "1020054528 B（972.8 MiB、上限の 95.0%）");
        let (r, note) = judge_heap(&accepted(), "NG 2147483648\n", limit);
        assert_eq!(r, SmokeResult::Ng);
        assert!(
            note.starts_with("2147483648 B（2048.0 MiB、上限の 200.0%）"),
            "{note}"
        );
        for bad in ["OK", "OK x", "MAYBE 1", ""] {
            assert_eq!(
                judge_heap(&accepted(), bad, limit).0,
                SmokeResult::Ng,
                "{bad:?}"
            );
        }
    }
}
