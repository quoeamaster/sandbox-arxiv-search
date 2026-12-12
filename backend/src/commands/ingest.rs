//! `arxiv-search ingest <FILE>`: thin CLI wrapper around [`crate::ingest`].

use std::path::{Path, PathBuf};

use anyhow::Context;
use tokio::io::BufReader;
use tokio_util::sync::CancellationToken;

use crate::cli::IngestArgs;
use crate::config::Config;
use crate::es;
use crate::ingest::{self, IngestOptions, LoadMode, ProgressMode};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IngestError {
    #[error("cannot read {path}: {reason}")]
    Unreadable { path: PathBuf, reason: String },
}

/// The file must exist, be a regular file and be readable. Returns its size.
pub fn check_readable(file: &Path) -> Result<u64, IngestError> {
    let unreadable = |reason: String| IngestError::Unreadable {
        path: file.to_path_buf(),
        reason,
    };
    let meta = std::fs::metadata(file).map_err(|e| unreadable(e.to_string()))?;
    if meta.is_dir() {
        return Err(unreadable("is a directory".to_owned()));
    }
    std::fs::File::open(file).map_err(|e| unreadable(e.to_string()))?;
    Ok(meta.len())
}

/// The ingest options the CLI flags stand for.
pub fn options(args: &IngestArgs, total_bytes: u64) -> IngestOptions {
    IngestOptions {
        batch_size: usize::try_from(args.batch_size).unwrap_or(usize::MAX),
        concurrency: usize::try_from(args.concurrency).unwrap_or(usize::MAX),
        skip: args.skip,
        limit: args.limit,
        progress: ProgressMode::Auto,
        total_bytes: Some(total_bytes),
        ..IngestOptions::new(LoadMode::for_cli(args.light, args.limit))
    }
}

/// The input name used in rogue ids (`<source>#L<N>`): the file name.
pub fn source_name(file: &Path) -> String {
    file.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.display().to_string())
}

/// Run the ingest and print the report. Returns the process exit code.
pub async fn run(config: &Config, args: &IngestArgs) -> anyhow::Result<u8> {
    let total_bytes = check_readable(&args.file)?;
    let client =
        es::build_client(&config.es_url).context("cannot build the Elasticsearch client")?;
    let file = tokio::fs::File::open(&args.file)
        .await
        .with_context(|| format!("cannot open {}", args.file.display()))?;
    let reader = BufReader::with_capacity(1024 * 1024, file);

    let cancel = CancellationToken::new();
    tokio::spawn(watch_signals(cancel.clone()));

    let opts = options(args, total_bytes);
    tracing::info!(
        file = %args.file.display(),
        mode = ?opts.mode,
        skip = opts.skip,
        limit = ?opts.limit,
        "ingest started"
    );
    let report = ingest::run(&client, reader, &source_name(&args.file), &opts, cancel).await?;
    if args.json {
        println!("{}", report.to_json());
    } else {
        print!("{}", report.to_text());
    }
    Ok(report.exit_code())
}

/// First SIGINT / SIGTERM: graceful stop. Second: exit at once with 130
/// (the next run resets a `refresh_interval` left at -1).
async fn watch_signals(cancel: CancellationToken) {
    shutdown_signal().await;
    tracing::warn!("signal received: stopping after in-flight batches (again to exit now)");
    cancel.cancel();
    shutdown_signal().await;
    eprintln!("second signal: exiting now");
    std::process::exit(130);
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    use crate::cli::{Cli, Command};

    fn args(argv: &[&str]) -> IngestArgs {
        let mut full = vec!["arxiv-search", "ingest"];
        full.extend_from_slice(argv);
        match Cli::try_parse_from(full).unwrap().command {
            Command::Ingest(a) => a,
            Command::Serve(_) => unreachable!(),
        }
    }

    #[test]
    fn missing_file_is_unreadable() {
        let err = check_readable(Path::new("/nonexistent/dump.json")).unwrap_err();
        assert!(matches!(err, IngestError::Unreadable { .. }));
        assert!(
            err.to_string()
                .starts_with("cannot read /nonexistent/dump.json: ")
        );
    }

    #[test]
    fn directory_is_unreadable() {
        let err = check_readable(&std::env::temp_dir()).unwrap_err();
        assert!(err.to_string().ends_with("is a directory"), "{err}");
    }

    #[test]
    fn readable_file_returns_its_size() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let size = check_readable(&manifest).unwrap();
        assert_eq!(size, std::fs::metadata(&manifest).unwrap().len());
    }

    #[test]
    fn flags_map_to_options() {
        let heavy = options(&args(&["/f.json"]), 123);
        assert_eq!(heavy.mode, LoadMode::Heavy);
        assert_eq!((heavy.batch_size, heavy.concurrency), (1000, 4));
        assert_eq!(heavy.total_bytes, Some(123));

        let light = options(
            &args(&[
                "/f.json",
                "--limit",
                "5",
                "--skip",
                "2",
                "--batch-size",
                "7",
            ]),
            0,
        );
        println!("{light:?}");
        assert_eq!(light.mode, LoadMode::Light, "--limit implies light");
        assert_eq!((light.limit, light.skip, light.batch_size), (Some(5), 2, 7));
    }

    #[test]
    fn source_is_the_file_name() {
        assert_eq!(source_name(Path::new("/data/dump.json")), "dump.json");
    }
}
