//! The run report: printed by the CLI (text or `--json`), returned by future API wrappers.

use std::fmt::Write as _;
use std::time::Duration;

use serde::Serialize;

use super::progress::docs_per_sec;

/// Heavy: `refresh_interval: -1` during the load. Light: index settings untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LoadMode {
    Heavy,
    Light,
}

impl LoadMode {
    /// CLI rule: Heavy by default; `--light` or `--limit` mean Light.
    pub fn for_cli(light: bool, limit: Option<u64>) -> Self {
        if light || limit.is_some() {
            LoadMode::Light
        } else {
            LoadMode::Heavy
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Completed,
    Aborted,
    Interrupted,
}

/// Non-fatal problems, e.g. a stale `refresh_interval: -1` that was reset.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Warnings {
    pub count: usize,
    pub context: Vec<String>,
}

impl Warnings {
    /// Record a warning and log it at WARN level.
    pub fn push(&mut self, message: impl Into<String>) {
        let message = message.into();
        tracing::warn!("{message}");
        self.context.push(message);
        self.count = self.context.len();
    }
}

/// Per-document counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub indexed: u64,
    pub overwrite: u64,
    pub rogue: u64,
    pub failed: u64,
}

impl Counts {
    pub fn add(&mut self, other: Counts) {
        self.indexed += other.indexed;
        self.overwrite += other.overwrite;
        self.rogue += other.rogue;
        self.failed += other.failed;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunReport {
    pub source: String,
    pub read: u64,
    /// New docs in the main index.
    pub indexed: u64,
    /// Copies whose id already existed: replaced it, or lost to a newer copy (Q13).
    pub overwrite: u64,
    pub rogue: u64,
    pub failed: u64,
    pub skipped: u64,
    pub elapsed_ms: u64,
    pub last_acked_line: u64,
    pub mode: LoadMode,
    pub outcome: Outcome,
    /// Why the run aborted, if it did.
    pub error: Option<String>,
    pub warnings: Warnings,
}

impl RunReport {
    /// 0 completed (rogue allowed), 1 failed docs or abort, 130 interrupted.
    pub fn exit_code(&self) -> u8 {
        match self.outcome {
            Outcome::Interrupted => 130,
            Outcome::Aborted => 1,
            Outcome::Completed if self.failed > 0 => 1,
            Outcome::Completed => 0,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("report serializes")
    }

    pub fn to_text(&self) -> String {
        let elapsed = Duration::from_millis(self.elapsed_ms);
        let rate = docs_per_sec(self.indexed + self.overwrite + self.rogue, elapsed);
        let outcome = match self.outcome {
            Outcome::Completed => "completed",
            Outcome::Aborted => "aborted",
            Outcome::Interrupted => "interrupted",
        };
        let mode = match self.mode {
            LoadMode::Heavy => "heavy",
            LoadMode::Light => "light",
        };
        let mut s = String::new();
        let _ = writeln!(
            s,
            "ingest {outcome} ({mode} mode) in {:.1}s: {}",
            elapsed.as_secs_f64(),
            self.source
        );
        for (label, value) in [
            ("read", self.read),
            ("indexed", self.indexed),
            ("overwrite", self.overwrite),
            ("rogue", self.rogue),
            ("failed", self.failed),
            ("skipped", self.skipped),
            ("last acked line", self.last_acked_line),
        ] {
            let _ = writeln!(s, "  {label:<16} {value}");
        }
        let _ = writeln!(s, "  {:<16} {rate:.0}", "docs/s");
        if let Some(error) = &self.error {
            let _ = writeln!(s, "error: {error}");
        }
        if self.outcome != Outcome::Completed {
            let _ = writeln!(s, "resume with: --skip {}", self.last_acked_line);
        }
        if self.warnings.count > 0 {
            let _ = writeln!(s, "warnings ({}):", self.warnings.count);
            for w in &self.warnings.context {
                let _ = writeln!(s, "  - {w}");
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(outcome: Outcome, failed: u64) -> RunReport {
        RunReport {
            source: "dump.json".into(),
            read: 10,
            indexed: 7,
            overwrite: 0,
            rogue: 2,
            failed,
            skipped: 1,
            elapsed_ms: 2000,
            last_acked_line: 10,
            mode: LoadMode::Heavy,
            outcome,
            error: None,
            warnings: Warnings::default(),
        }
    }

    // U6
    #[test]
    fn exit_codes_follow_outcome_and_failures() {
        assert_eq!(report(Outcome::Completed, 0).exit_code(), 0);
        assert_eq!(report(Outcome::Completed, 1).exit_code(), 1);
        assert_eq!(report(Outcome::Aborted, 0).exit_code(), 1);
        assert_eq!(report(Outcome::Interrupted, 0).exit_code(), 130);
    }

    #[test]
    fn json_shape_includes_warnings_count_and_context() {
        let mut r = report(Outcome::Completed, 0);
        r.warnings
            .push("refresh_interval = -1, reset to default (1s)");
        let v: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
        println!("{}", r.to_json());
        assert_eq!(
            v,
            json!({
                "source": "dump.json", "read": 10, "indexed": 7, "overwrite": 0, "rogue": 2, "failed": 0,
                "skipped": 1, "elapsed_ms": 2000, "last_acked_line": 10,
                "mode": "heavy", "outcome": "completed", "error": null,
                "warnings": {"count": 1, "context": ["refresh_interval = -1, reset to default (1s)"]}
            })
        );
    }

    #[test]
    fn text_shows_counts_and_resume_hint_when_not_completed() {
        let mut r = report(Outcome::Aborted, 0);
        r.rogue = 3; // (7 + 3) docs / 2 s = 5 docs/s
        r.error = Some("ES down".into());
        let text = r.to_text();
        println!("{text}");
        assert!(text.starts_with("ingest aborted (heavy mode) in 2.0s: dump.json"));
        assert!(text.contains("  indexed          7\n"));
        assert!(text.contains("  overwrite        0\n"));
        assert!(text.contains("  docs/s           5\n"));
        assert!(text.contains("error: ES down"));
        assert!(text.contains("resume with: --skip 10"));
        assert!(
            !report(Outcome::Completed, 0)
                .to_text()
                .contains("resume with")
        );
    }

    #[test]
    fn load_mode_for_cli() {
        assert_eq!(LoadMode::for_cli(false, None), LoadMode::Heavy);
        assert_eq!(LoadMode::for_cli(true, None), LoadMode::Light);
        assert_eq!(LoadMode::for_cli(false, Some(10)), LoadMode::Light);
    }
}
