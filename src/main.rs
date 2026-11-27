use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use mofe_judge_worker::config::{self, Config};
use mofe_judge_worker::lang::LanguagesFile;
use mofe_judge_worker::smoke;

#[derive(Parser)]
#[command(version, about = "MofeJudge の判定 worker")]
struct Cli {
    /// 設定ファイル（無ければ既定値。環境変数 MOFE_* で上書き）
    #[arg(long, global = true, default_value = config::DEFAULT_PATH)]
    config: PathBuf,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// worker を常駐させる（DB からジョブを取って判定する）
    Run,
    /// languages.toml の検証と languages.json の出力
    Languages {
        #[command(subcommand)]
        command: LanguagesCommand,
    },
    /// tests/smoke/<key>/ のケースを go-judge で動かして確かめる
    Smoke(SmokeArgs),
}

#[derive(clap::Args)]
struct SmokeArgs {
    /// go-judge の URL
    #[arg(long, default_value = "http://localhost:5050")]
    gojudge: String,
    /// go-judge の auth token
    #[arg(long, env = "MOFE_GOJUDGE_AUTH_TOKEN")]
    auth_token: Option<String>,
    /// 対象の言語（key か alias、カンマ区切り）
    #[arg(
        long,
        value_delimiter = ',',
        required_unless_present = "all",
        conflicts_with = "all"
    )]
    lang: Vec<String>,
    /// active な言語すべて
    #[arg(long)]
    all: bool,
    /// コンパイラ・インタプリタが無い言語は SKIP にする
    #[arg(long)]
    available_only: bool,
    /// cpuSetLimit（例: 0、2-3）
    #[arg(long, default_value = "0")]
    cpu: String,
    #[arg(long, default_value = "languages.toml")]
    languages: PathBuf,
    #[arg(long, default_value = "tests/smoke")]
    cases: PathBuf,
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
        Some(Command::Smoke(a)) => {
            let opts = smoke::Options {
                gojudge: a.gojudge,
                auth_token: a.auth_token,
                languages: a.languages,
                cases_dir: a.cases,
                keys: a.lang,
                available_only: a.available_only,
                cpu: Some(a.cpu),
            };
            let ok = tokio::runtime::Runtime::new()?.block_on(smoke::run(&opts))?;
            if !ok {
                anyhow::bail!("smoke: NG があります");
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
    }
}
