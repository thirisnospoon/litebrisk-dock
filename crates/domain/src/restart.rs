//! When the supervisor restarts a dock that exited unexpectedly (ADR 0003).

use std::collections::VecDeque;
use std::time::Duration;

/// What to do after an unexpected exit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Start the dock again after this delay.
    Restart { after: Duration },
    /// The dock keeps failing: stop restarting it.
    GiveUp,
}

/// Restarts with growing delays, and gives up when the failures in a sliding window exceed the
/// number of delays.
#[derive(Debug, Clone)]
pub struct RestartPolicy {
    window: Duration,
    delays: Vec<Duration>,
    /// When recent failures happened, measured from a fixed start, oldest first.
    failures: VecDeque<Duration>,
}

impl RestartPolicy {
    /// `delays[n]` is the wait before the restart that follows the `n + 1`-th failure inside
    /// `window`. One failure more than there are delays gives up.
    #[must_use]
    pub fn new(window: Duration, delays: Vec<Duration>) -> Self {
        Self {
            window,
            failures: VecDeque::with_capacity(delays.len() + 1),
            delays,
        }
    }

    /// The policy from ADR 0003: three restarts a minute, after 0 ms, 500 ms and 2 s.
    #[must_use]
    pub fn standard() -> Self {
        Self::new(
            Duration::from_secs(60),
            vec![
                Duration::ZERO,
                Duration::from_millis(500),
                Duration::from_secs(2),
            ],
        )
    }

    /// Records a failure at `now` (time since any fixed start, never going backwards) and
    /// decides what follows.
    pub fn on_failure(&mut self, now: Duration) -> Decision {
        while let Some(&oldest) = self.failures.front() {
            if now.saturating_sub(oldest) >= self.window {
                self.failures.pop_front();
            } else {
                break;
            }
        }
        self.failures.push_back(now);
        match self.delays.get(self.failures.len() - 1) {
            Some(&after) => Decision::Restart { after },
            None => Decision::GiveUp,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn restarts_with_growing_delays_then_gives_up() {
        let mut policy = RestartPolicy::standard();
        assert_eq!(
            policy.on_failure(secs(0)),
            Decision::Restart {
                after: Duration::ZERO
            }
        );
        assert_eq!(
            policy.on_failure(secs(1)),
            Decision::Restart {
                after: Duration::from_millis(500)
            }
        );
        assert_eq!(
            policy.on_failure(secs(2)),
            Decision::Restart { after: secs(2) }
        );
        assert_eq!(policy.on_failure(secs(3)), Decision::GiveUp);
    }

    #[test]
    fn failures_outside_the_window_are_forgotten() {
        let mut policy = RestartPolicy::standard();
        policy.on_failure(secs(0));
        policy.on_failure(secs(10));
        policy.on_failure(secs(20));
        // The failure at 0 s is a minute old at 60 s; two remain in the window.
        assert_eq!(
            policy.on_failure(secs(60)),
            Decision::Restart { after: secs(2) }
        );
    }

    #[test]
    fn a_dock_that_crashes_once_a_day_is_always_restarted_at_once() {
        let mut policy = RestartPolicy::standard();
        for day in 0..30 {
            assert_eq!(
                policy.on_failure(secs(day * 86_400)),
                Decision::Restart {
                    after: Duration::ZERO
                }
            );
        }
    }

    #[test]
    fn no_delays_gives_up_on_the_first_failure() {
        let mut policy = RestartPolicy::new(secs(60), Vec::new());
        assert_eq!(policy.on_failure(secs(0)), Decision::GiveUp);
    }
}
