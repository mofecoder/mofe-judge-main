//! smoke: `tests/smoke/<key>/` のケースを go-judge で compile → run し、期待出力と比べる。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::gojudge::{Client, CmdFile, RunResult, Status};
use crate::lang::{Language, LanguagesFile, request};

pub const CASES: [&str; 4] = ["hello", "stdin", "recursion", "threads"];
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
}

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

async fn smoke_language(
    client: &Client,
    opts: &Options,
    lang: &Language,
    rows: &mut Vec<Row>,
    created: &mut Vec<String>,
) -> Result<()> {
    let dir = opts.cases_dir.join(&lang.key);
    let cpu = opts.cpu.as_deref();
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

        // compile
        let mut artifact_ids = BTreeMap::new();
        if let Some(req) = request::compile(lang, &source, cpu, lang.compile_cores()) {
            let r = client.run(&req).await?.remove(0);
            created.extend(r.file_ids.values().cloned());
            if opts.available_only && is_missing_command(&r) {
                row(
                    "(all)",
                    Some(&r),
                    SmokeResult::Skip,
                    "コンパイラが無い".into(),
                );
                return Ok(());
            }
            if r.status != Status::Accepted || r.file_ids.len() != lang.artifacts.len() {
                let msg = format!(
                    "{}{}",
                    r.files.get("stderr").map(String::as_str).unwrap_or(""),
                    r.error.as_deref().unwrap_or("")
                );
                row(
                    case,
                    Some(&r),
                    SmokeResult::Ng,
                    format!("compile: {}", first_line(&msg)),
                );
                continue;
            }
            artifact_ids = r.file_ids;
        }

        // run
        let req = request::run(
            lang,
            CmdFile::content(stdin),
            request::run_copy_in(lang, &source, &artifact_ids),
            request::RunLimits {
                time_limit_ms: TIME_LIMIT_MS,
                memory_limit: request::DEFAULT_MEMORY_LIMIT,
            },
            cpu,
        );
        let r = client.run(&req).await?.remove(0);
        created.extend(r.file_ids.values().cloned());
        if opts.available_only && lang.compile.is_none() && is_missing_command(&r) {
            row(
                "(all)",
                Some(&r),
                SmokeResult::Skip,
                "インタプリタが無い".into(),
            );
            return Ok(());
        }
        let stdout = match r.file_ids.get("stdout") {
            Some(id) => String::from_utf8_lossy(&client.get_file(id).await?).into_owned(),
            None => String::new(),
        };
        let (result, note) = if r.status != Status::Accepted {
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
                format!("出力が違う: {:?}", first_line(&stdout)),
            )
        } else {
            (SmokeResult::Ok, String::new())
        };
        row(case, Some(&r), result, note);
    }
    Ok(())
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
