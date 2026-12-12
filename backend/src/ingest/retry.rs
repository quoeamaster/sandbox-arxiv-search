//! Backoff between retries of a `_bulk` request (PRD §4).

use std::time::Duration;

/// One first try, then one retry per entry in `delays`, waiting that long before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryPolicy {
    pub delays: Vec<Duration>,
}

impl Default for RetryPolicy {
    /// 5 retries after 1, 2, 4, 8 and 16 s: about 31 s of waiting, ~1 min with request time.
    fn default() -> Self {
        Self::exponential(Duration::from_secs(1), 5)
    }
}

impl RetryPolicy {
    /// `retries` delays, starting at `first` and doubling.
    pub fn exponential(first: Duration, retries: u32) -> Self {
        Self {
            delays: (0..retries).map(|k| first * 2u32.pow(k)).collect(),
        }
    }

    /// Wait before retry number `retry` (0-based), or `None` when retries are used up.
    pub fn delay(&self, retry: usize) -> Option<Duration> {
        self.delays.get(retry).copied()
    }

    /// Total number of attempts, including the first.
    pub fn max_attempts(&self) -> usize {
        self.delays.len() + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // U4
    #[test]
    fn default_is_five_doubling_retries() {
        let p = RetryPolicy::default();
        let secs: Vec<u64> = p.delays.iter().map(Duration::as_secs).collect();
        println!("delays (s) = {secs:?}, attempts = {}", p.max_attempts());
        assert_eq!(secs, vec![1, 2, 4, 8, 16]);
        assert_eq!(p.max_attempts(), 6);
        assert_eq!(p.delay(4), Some(Duration::from_secs(16)));
        assert_eq!(p.delay(5), None);
    }

    #[test]
    fn zero_retries_means_one_attempt() {
        let p = RetryPolicy::exponential(Duration::from_millis(1), 0);
        assert_eq!(p.max_attempts(), 1);
        assert_eq!(p.delay(0), None);
    }
}
