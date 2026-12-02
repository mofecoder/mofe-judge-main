use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use mofe_judge_worker::config::{self, Config};
use mofe_judge_worker::lang::LanguagesFile;
use mofe_judge_worker::shadow;
use mofe_judge_worker::smoke;

#[derive(Parser)]
#[command(version, about = "MofeJudge のジャッジ worker")]
struct Cli {
    /// 設定ファイル（無ければデフォルト値。環境変数 MOFE_* で上書き）
    #[arg(long, global = true, default_value = config::DEFAULT_PATH)]
    config: PathBuf,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// worker を常駐させる（DB からジョブを取ってジャッジする）
    Run,
    /// languages.toml の検証と languages.json の出力
    Languages {
        #[command(subcommand)]
        command: LanguagesCommand,
    },
    /// tests/smoke/<key>/ のケースを go-judge で動かして確かめる
    Smoke(smoke::Options),
    /// 旧ジャッジがジャッジした提出をジャッジし直し、結果を JSONL に書く（DB には書かない）
    Shadow(shadow::Options),
    /// shadow の JSONL を分けて Markdown を出す（「それ以外」があれば終了コード 1）
    ShadowReport(ShadowReportArgs),
}

#[derive(clap::Args)]
struct ShadowReportArgs {
    /// shadow の JSONL（複数可。`-` は標準入力。同じ id は後のものを使う）
    #[arg(required = true)]
    jsonl: Vec<PathBuf>,
    /// 受け入れのリスト（docs/go-judge/shadow-accepted.toml）
    #[arg(long)]
    accept: Option<PathBuf>,
}

#[derive(Subcommand)]
enum LanguagesCommand {
    /// languages.toml を検証する
    Check { path: PathBuf },
    /// languages.json を出力する（path を省くと標準出力）
    ExportJson {
        /// languages.toml
        #[arg(long, default_value = "languages.toml")]
        languages: PathBuf,
        path: Option<PathBuf>,
    },
    /// 旧ジャッジがジャッジする lang（active な言語の alias）を出す
    LegacyLangs {
        /// languages.toml
        #[arg(long, default_value = "languages.toml")]
        languages: PathBuf,
        /// SQL の IN (...) に入れる形（'a','b',...）で1行に出す
        #[arg(long)]
        sql: bool,
    },
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    let cli = Cli::parse();
    match cli.command {
        Some(Command::Run) => {
            let config = Config::load(&cli.config)?;
            tokio::runtime::Runtime::new()?.block_on(mofe_judge_worker::worker::run(config))
        }
        Some(Command::Languages { command }) => languages(command),
        Some(Command::Smoke(opts)) => {
            let ok = tokio::runtime::Runtime::new()?.block_on(smoke::run(&opts))?;
            if !ok {
                anyhow::bail!("smoke: NG があります");
            }
            Ok(())
        }
        Some(Command::Shadow(opts)) => {
            let config = Config::load(&cli.config)?;
            tokio::runtime::Runtime::new()?.block_on(shadow::run(config, opts))
        }
        Some(Command::ShadowReport(a)) => {
            let accept = match &a.accept {
                Some(p) => shadow::report::AcceptList::load(p)?,
                None => Default::default(),
            };
            let lines = shadow::report::read_lines(&a.jsonl)?;
            let report = shadow::report::build(&lines, &accept);
            print!("{}", report.markdown());
            if !report.other.is_empty() {
                eprintln!(
                    "shadow-report: 「それ以外」が {} 件ある",
                    report.other.len()
                );
                std::process::exit(1);
            }
            Ok(())
        }
        None => {
            let _ = Config::load(&cli.config)?;
            use clap::CommandFactory;
            Cli::command().print_help()?;
            Ok(())
        }
    }
}

fn languages(command: LanguagesCommand) -> Result<()> {
    match command {
        LanguagesCommand::Check { path } => {
            let file = LanguagesFile::load(&path)?;
            let errors = file.validate();
            if errors.is_empty() {
                println!("{}: OK（{} 言語）", path.display(), file.languages.len());
                Ok(())
            } else {
                for e in &errors {
                    eprintln!("{}: {e}", path.display());
                }
                anyhow::bail!("{} 件のエラー", errors.len())
            }
        }
        LanguagesCommand::ExportJson { languages, path } => {
            let json = LanguagesFile::load_checked(&languages)?.export_json();
            match path {
                Some(p) => std::fs::write(&p, json)?,
                None => print!("{json}"),
            }
            Ok(())
        }
        LanguagesCommand::LegacyLangs { languages, sql } => {
            let file = LanguagesFile::load_checked(&languages)?;
            let langs = file.legacy_langs();
            if sql {
                let quoted: Vec<String> = langs.iter().map(|l| format!("'{l}'")).collect();
                println!("{}", quoted.join(","));
            } else {
                for l in langs {
                    println!("{l}");
                }
            }
            Ok(())
        }
    }
}
