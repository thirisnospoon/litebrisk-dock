//! How long the drawing is waited for, and when it is tried again. The PC may sleep meanwhile.

use std::time::{Duration, Instant};

/// A drawing process that shows nothing for so long hangs.
const HANGS: Duration = Duration::from_secs(10 * 60);
/// The thread looks once a minute. More than this between two looks is sleep, in which the drawing
/// process stood still as well.
const LOOK: Duration = Duration::from_secs(2 * 60);

const FIRST_RETRY: Duration = Duration::from_secs(5 * 60);
const LAST_RETRY: Duration = Duration::from_secs(60 * 60);

/// For how long the drawing process has shown nothing while the PC was awake.
#[derive(Debug)]
pub(super) struct Silence {
    lasted: Duration,
    looked: Instant,
}

impl Silence {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            lasted: Duration::ZERO,
            looked: now,
        }
    }

    /// Whether the process hangs.
    pub(super) fn is_too_long(&mut self, now: Instant) -> bool {
        self.lasted += now.duration_since(self.looked).min(LOOK);
        self.looked = now;
        self.lasted > HANGS
    }
}

/// When to draw again after failures: soon at first, as most pass.
#[derive(Debug, Default)]
pub(super) struct Retry {
    failures: u32,
    at: Option<Instant>,
}

impl Retry {
    pub(super) fn failed(&mut self, now: Instant) {
        let wait = FIRST_RETRY * 2u32.pow(self.failures.min(4));
        self.failures += 1;
        self.at = Some(now + wait.min(LAST_RETRY));
    }

    pub(super) fn is_due(&self, now: Instant) -> bool {
        self.at.is_none_or(|at| now >= at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn sleep_is_not_taken_for_a_process_that_hangs() {
        let start = Instant::now();
        let mut silence = Silence::new(start);
        assert!(!silence.is_too_long(start + MINUTE));
        assert!(!silence.is_too_long(start + MINUTE * 600));
        assert!(!silence.is_too_long(start + MINUTE * 601));
    }

    #[test]
    fn a_process_that_shows_nothing_for_minutes_hangs() {
        let start = Instant::now();
        let mut silence = Silence::new(start);
        let hangs = (1..60).find(|&minute| silence.is_too_long(start + MINUTE * minute));
        assert_eq!(hangs, Some(11));
    }

    #[test]
    fn failures_are_tried_again_soon_and_then_hourly() {
        let now = Instant::now();
        let mut retry = Retry::default();
        assert!(retry.is_due(now));
        for minutes in [5, 10, 20, 40, 60, 60] {
            retry.failed(now);
            assert!(!retry.is_due(now + MINUTE * (minutes - 1)));
            assert!(retry.is_due(now + MINUTE * minutes));
        }
    }
}
