//! Acknowledgement watermark (`last_acked_line`) and progress display.

use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::time::Duration;

use indicatif::{ProgressBar, ProgressStyle};

/// Batches finish out of order. The watermark is the highest line N such that every line
/// up to N is acknowledged, so `--skip N` never skips an unacknowledged line.
#[derive(Debug, Clone)]
pub struct AckTracker {
    watermark: u64,
    done: BTreeMap<u64, u64>,
}

impl AckTracker {
    /// `start` = lines skipped with `--skip` (they count as acknowledged).
    pub fn new(start: u64) -> Self {
        Self {
            watermark: start,
            done: BTreeMap::new(),
        }
    }

    /// Mark lines `first..=last` as acknowledged.
    pub fn ack(&mut self, first: u64, last: u64) {
        self.done.insert(first, last);
        while let Some((&first, &last)) = self.done.first_key_value() {
            if first > self.watermark + 1 {
                break;
            }
            self.watermark = self.watermark.max(last);
            self.done.remove(&first);
        }
    }

    pub fn watermark(&self) -> u64 {
        self.watermark
    }
}

/// How progress is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressMode {
    /// Bar on a terminal, otherwise an INFO log line every [`LOG_EVERY`] lines.
    Auto,
    Hidden,
}

pub const LOG_EVERY: u64 = 100_000;

pub enum Progress {
    Bar(ProgressBar),
    Log { next: u64 },
    Hidden,
}

impl Progress {
    /// `total_bytes`: input size, for the bar's ETA (unknown for streams).
    pub fn new(mode: ProgressMode, total_bytes: Option<u64>) -> Self {
        match mode {
            ProgressMode::Hidden => Progress::Hidden,
            ProgressMode::Auto if std::io::stderr().is_terminal() => {
                let bar = match total_bytes {
                    Some(total) => ProgressBar::new(total),
                    None => ProgressBar::no_length(),
                };
                bar.set_style(
                    ProgressStyle::with_template(
                        "{elapsed_precise} [{wide_bar}] {binary_bytes}/{binary_total_bytes} \
                         ETA {eta} | {msg}",
                    )
                    .expect("valid template")
                    .progress_chars("=> "),
                );
                bar.enable_steady_tick(Duration::from_millis(500));
                Progress::Bar(bar)
            }
            ProgressMode::Auto => Progress::Log { next: LOG_EVERY },
        }
    }

    /// Called after each finished batch.
    pub fn update(&mut self, bytes: u64, lines_read: u64, stored: u64, elapsed: Duration) {
        let rate = docs_per_sec(stored, elapsed);
        match self {
            Progress::Bar(bar) => {
                bar.set_position(bytes);
                bar.set_message(format!(
                    "{lines_read} lines, {stored} docs, {rate:.0} docs/s"
                ));
            }
            Progress::Log { next } => {
                if lines_read >= *next {
                    tracing::info!(
                        lines_read,
                        stored,
                        docs_per_sec = rate as u64,
                        "ingest progress"
                    );
                    *next = (lines_read / LOG_EVERY + 1) * LOG_EVERY;
                }
            }
            Progress::Hidden => {}
        }
    }

    pub fn finish(&self) {
        if let Progress::Bar(bar) = self {
            bar.finish_and_clear();
        }
    }
}

pub fn docs_per_sec(docs: u64, elapsed: Duration) -> f64 {
    let secs = elapsed.as_secs_f64();
    if secs > 0.0 { docs as f64 / secs } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    // U5
    #[test]
    fn watermark_waits_for_gaps_and_handles_out_of_order_acks() {
        let mut t = AckTracker::new(0);
        t.ack(1001, 2000);
        println!("after 1001-2000: {}", t.watermark());
        assert_eq!(t.watermark(), 0, "lines 1-1000 are not acked yet");
        t.ack(2001, 3000);
        assert_eq!(t.watermark(), 0);
        t.ack(1, 1000);
        println!("after 1-1000: {}", t.watermark());
        assert_eq!(t.watermark(), 3000);
    }

    #[test]
    fn watermark_starts_at_skip() {
        let mut t = AckTracker::new(500);
        assert_eq!(t.watermark(), 500);
        t.ack(501, 600);
        assert_eq!(t.watermark(), 600);
        t.ack(700, 800);
        assert_eq!(t.watermark(), 600);
    }

    #[test]
    fn docs_per_sec_handles_zero_elapsed() {
        assert_eq!(docs_per_sec(10, Duration::ZERO), 0.0);
        assert_eq!(docs_per_sec(10, Duration::from_secs(2)), 5.0);
    }
}
