//! Even steps for motion from the compositor's frame times.

use std::time::Duration;

/// Turns the time each frame will be shown at into the step from the frame before.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameClock {
    last: Option<Duration>,
}

impl FrameClock {
    /// The step to the frame shown at `next`, on a display that shows one every `period`.
    /// Zero for the first frame.
    ///
    /// Call it once per frame shown. The compositor now and then reports the same time for
    /// two frames in a row and catches up with the third. Taken as it is, that stops the
    /// motion for a frame and then doubles it, so a step is never shorter than one period.
    pub fn step(&mut self, next: Duration, period: Duration) -> Duration {
        let Some(last) = self.last else {
            self.last = Some(next);
            return Duration::ZERO;
        };
        let next = next.max(last + period);
        self.last = Some(next);
        next - last
    }

    /// Motion stopped: the next frame is a first one again.
    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: Duration = Duration::from_millis(16);

    fn steps(times: &[u64]) -> Vec<u64> {
        let mut clock = FrameClock::default();
        times
            .iter()
            .map(|at| clock.step(Duration::from_millis(*at), PERIOD).as_millis() as u64)
            .collect()
    }

    #[test]
    fn frames_in_time_are_a_period_apart() {
        assert_eq!(steps(&[100, 116, 132]), [0, 16, 16]);
    }

    #[test]
    fn a_time_reported_twice_does_not_stop_the_motion() {
        assert_eq!(steps(&[100, 100, 132, 148]), [0, 16, 16, 16]);
        assert_eq!(steps(&[100, 116, 116, 132, 148]), [0, 16, 16, 16, 16]);
    }

    #[test]
    fn a_missed_frame_makes_a_longer_step() {
        assert_eq!(steps(&[100, 148, 164]), [0, 48, 16]);
    }

    #[test]
    fn motion_starts_anew_after_a_reset() {
        let mut clock = FrameClock::default();
        clock.step(Duration::from_millis(100), PERIOD);
        clock.reset();
        assert_eq!(clock.step(Duration::from_secs(9), PERIOD), Duration::ZERO);
    }
}
