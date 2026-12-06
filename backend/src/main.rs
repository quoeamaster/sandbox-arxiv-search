use std::process::ExitCode;

use clap::Parser;

use arxiv_search::cli::{Cli, Command};
use arxiv_search::commands::{ingest, serve};
use arxiv_search::config::{self, EnvLayers};
use arxiv_search::logging;

/// Exit codes: 0 success, 1 runtime/config error, 2 CLI usage error (clap).
fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<()> {
    let env = EnvLayers::load(cli.global.env_file.as_deref())?;
    let config = config::resolve(&cli.global, &env)?;
    logging::init(&config.log_level);

    match cli.command {
        Command::Serve(args) => {
            let bind = config::resolve_bind(args.bind.as_deref(), &env)?;
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?
                .block_on(serve::run(&config, bind))
        }
        Command::Ingest(args) => Ok(ingest::run(&args.file)?),
    }
}
