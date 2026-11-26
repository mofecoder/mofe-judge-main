use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use mofe_judge_worker::config::{self, Config};
use mofe_judge_worker::lang::LanguagesFile;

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
    /// languages.toml の検証と languages.json の出力
    Languages {
        #[command(subcommand)]
        command: LanguagesCommand,
    },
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
        Some(Command::Languages { command }) => languages(command),
        None => {
            // ワーカー本体のループは S7。今はヘルプを出す。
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
