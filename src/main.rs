use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use mofe_judge_worker::config::{self, Config};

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
enum Command {}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    let cli = Cli::parse();
    match cli.command {
        None => {
            // ワーカー本体のループは S7。今はヘルプを出す。
            let _ = Config::load(&cli.config)?;
            use clap::CommandFactory;
            Cli::command().print_help()?;
            Ok(())
        }
    }
}
