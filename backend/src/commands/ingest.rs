//! `arxiv-search ingest <FILE>`: stub until sub-PRD #2.

use std::fs::File;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IngestError {
    #[error("cannot read {path}: {reason}")]
    Unreadable { path: PathBuf, reason: String },
    #[error("ingest is not implemented yet (sub-PRD #2)")]
    NotImplemented,
}

pub fn run(file: &Path) -> Result<(), IngestError> {
    let unreadable = |reason: String| IngestError::Unreadable {
        path: file.to_path_buf(),
        reason,
    };
    let meta = std::fs::metadata(file).map_err(|e| unreadable(e.to_string()))?;
    if meta.is_dir() {
        return Err(unreadable("is a directory".to_owned()));
    }
    File::open(file).map_err(|e| unreadable(e.to_string()))?;
    Err(IngestError::NotImplemented)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_unreadable() {
        let err = run(Path::new("/nonexistent/dump.json")).unwrap_err();
        assert!(matches!(err, IngestError::Unreadable { .. }));
        assert!(
            err.to_string()
                .starts_with("cannot read /nonexistent/dump.json: ")
        );
    }

    #[test]
    fn directory_is_unreadable() {
        let err = run(&std::env::temp_dir()).unwrap_err();
        assert!(err.to_string().ends_with("is a directory"), "{err}");
    }

    #[test]
    fn readable_file_is_not_implemented_yet() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert_eq!(run(&manifest).unwrap_err(), IngestError::NotImplemented);
    }
}
