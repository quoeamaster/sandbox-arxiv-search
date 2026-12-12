//! U7 / AC1 / AC3 / AC5: run the real binary and check help, errors and exit codes.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_arxiv-search"));
    // Isolate from the developer's environment: no inherited ES_URL / RUST_LOG / BIND_ADDR.
    cmd.env_remove("ES_URL")
        .env_remove("RUST_LOG")
        .env_remove("BIND_ADDR");
    cmd
}

/// An env file that sets nothing, so the repo's `.env` is not picked up.
fn empty_env_file() -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("arxiv-search-cli-test-{}.env", std::process::id()));
    std::fs::write(&path, "# empty\n").unwrap();
    path
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn help_lists_subcommands_and_global_options() {
    let out = bin().arg("--help").output().unwrap();
    assert!(out.status.success());
    let help = String::from_utf8_lossy(&out.stdout);
    for needle in ["serve", "ingest", "--es-url", "--log-level", "--env-file"] {
        assert!(help.contains(needle), "--help is missing {needle}:\n{help}");
    }
}

#[test]
fn missing_subcommand_exits_2() {
    let out = bin().output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn missing_es_url_exits_1_with_message() {
    let env_file = empty_env_file();
    let out = bin()
        .args(["ingest", "/nonexistent.json", "--env-file"])
        .arg(&env_file)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("ES_URL is not set: pass --es-url, set ES_URL, or add it to .env"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn missing_env_file_exits_1() {
    let out = bin()
        .args(["--env-file", "/nonexistent/arxiv.env", "ingest", "/x.json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("cannot load env file /nonexistent/arxiv.env"));
}

#[test]
fn ingest_missing_file_exits_1() {
    let out = bin()
        .args([
            "ingest",
            "/nonexistent/dump.json",
            "--es-url",
            "http://localhost:9200",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("cannot read /nonexistent/dump.json"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn ingest_with_unreachable_es_exits_1() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let out = bin()
        // Port 1 on localhost: connection refused right away.
        .args(["--es-url", "http://127.0.0.1:1", "ingest"])
        .arg(&manifest)
        .output()
        .unwrap();
    println!("stderr:\n{}", stderr(&out));
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("cannot prepare the index"));
}

// Sub-PRD #2 AC1
#[test]
fn ingest_help_lists_its_flags() {
    let out = bin().args(["ingest", "--help"]).output().unwrap();
    assert!(out.status.success());
    let help = String::from_utf8_lossy(&out.stdout);
    println!("{help}");
    for needle in [
        "--limit",
        "--skip",
        "--light",
        "--batch-size",
        "--concurrency",
        "--json",
    ] {
        assert!(help.contains(needle), "ingest --help is missing {needle}");
    }
}

#[test]
fn invalid_bind_exits_1() {
    let out = bin()
        .args([
            "serve",
            "--bind",
            "nope",
            "--es-url",
            "http://localhost:9200",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("invalid bind address `nope`"));
}
