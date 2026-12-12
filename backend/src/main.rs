use std::process::ExitCode;

use clap::Parser;

use arxiv_search::cli::{Cli, Command};
use arxiv_search::commands::{ingest, serve};
use arxiv_search::config::{self, EnvLayers};
use arxiv_search::logging;

/// Exit codes: 0 success, 1 runtime/config error (or failed docs in `ingest`),
/// 2 CLI usage error (clap), 130 `ingest` interrupted.
fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<u8> {
    let env = EnvLayers::load(cli.global.env_file.as_deref())?;
    let config = config::resolve(&cli.global, &env)?;
    logging::init(&config.log_level);

    let runtime = || {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
    };
    match cli.command {
        Command::Serve(args) => {
            let bind = config::resolve_bind(args.bind.as_deref(), &env)?;
            let cors = config::resolve_cors(&env)?;
            runtime()?.block_on(serve::run(&config, bind, cors))?;
            Ok(0)
        }
        Command::Ingest(args) => runtime()?.block_on(ingest::run(&config, &args)),
    }
}
