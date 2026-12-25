//! A critically damped spring, integrated exactly.
//!
//! Exact integration makes the motion independent of the frame rate: a 60 Hz and a 144 Hz
//! display, or a frame that came late, end at the same place at the same time. A critically
//! damped spring reaches its target as fast as possible without overshooting, and carries
//! its velocity over when the target changes mid-flight, so a reversed hover never jumps.

use std::time::Duration;

/// A value that moves toward a target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    value: f32,
    velocity: f32,
    target: f32,
    /// Angular frequency in 1/s. Larger is faster.
    omega: f32,
}

/// Below this distance and speed the spring snaps to its target and stops asking for frames.
/// The values the dock animates run from 0 to 1, so this is far below one pixel.
const REST_DISTANCE: f32 = 1e-3;
const REST_SPEED: f32 = 1e-2;

impl Spring {
    /// A spring at rest at `value` that comes to rest on a new target, from rest, in `settle`.
    #[must_use]
    pub fn new(value: f32, settle: Duration) -> Self {
        let seconds = settle.as_secs_f32().max(1e-3);
        Self {
            value,
            velocity: 0.0,
            target: value,
            // From rest the distance left is (1 + w t) e^(-w t) of the start; it falls under
            // REST_DISTANCE at w t = 9.23, and the speed is under REST_SPEED by then.
            omega: 9.23 / seconds,
        }
    }

    #[must_use]
    pub fn value(&self) -> f32 {
        self.value
    }

    #[must_use]
    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// From now on it comes to rest on a new target in `settle`, as [`new`](Self::new) says. It
    /// keeps its value and speed.
    pub fn retime(&mut self, settle: Duration) {
        self.omega = Self::new(self.target, settle).omega;
    }

    /// Whether the spring has reached its target and stopped.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.value == self.target && self.velocity == 0.0
    }

    /// Adds `other`, which settles in the same time: from now on this one is the sum of both,
    /// in value, speed and target.
    pub fn join(&mut self, other: &Self) {
        self.value += other.value;
        self.velocity += other.velocity;
        self.target += other.target;
    }

    /// Advances the spring by `dt`.
    pub fn step(&mut self, dt: Duration) {
        if self.is_settled() {
            return;
        }
        let t = dt.as_secs_f32();
        let w = self.omega;
        let x = self.value - self.target;
        let v = self.velocity;
        // x(t) = (x0 + (v0 + w x0) t) e^(-w t), the closed form for zeta = 1.
        let decay = (-w * t).exp();
        let c = v + w * x;
        let x_next = (x + c * t) * decay;
        let v_next = (v - w * c * t) * decay;
        if x_next.abs() < REST_DISTANCE && v_next.abs() < REST_SPEED {
            self.value = self.target;
            self.velocity = 0.0;
        } else {
            self.value = self.target + x_next;
            self.velocity = v_next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTLE: Duration = Duration::from_millis(200);

    fn run(spring: &mut Spring, total: Duration, frame: Duration) {
        let mut elapsed = Duration::ZERO;
        while elapsed < total {
            spring.step(frame);
            elapsed += frame;
        }
    }

    #[test]
    fn a_new_spring_is_settled() {
        let spring = Spring::new(0.5, SETTLE);
        assert!(spring.is_settled());
        assert_eq!(spring.value(), 0.5);
    }

    #[test]
    fn settles_on_the_target_within_the_settle_time() {
        let mut spring = Spring::new(0.0, SETTLE);
        spring.set_target(1.0);
        run(
            &mut spring,
            SETTLE + Duration::from_millis(50),
            Duration::from_millis(4),
        );
        assert!(spring.is_settled(), "value {}", spring.value());
        assert_eq!(spring.value(), 1.0);
    }

    #[test]
    fn never_overshoots() {
        let mut spring = Spring::new(0.0, SETTLE);
        spring.set_target(1.0);
        for _ in 0..200 {
            spring.step(Duration::from_millis(3));
            assert!(spring.value() <= 1.0, "overshot to {}", spring.value());
        }
    }

    #[test]
    fn the_frame_rate_does_not_change_the_motion() {
        let mut at_60 = Spring::new(0.0, SETTLE);
        let mut at_144 = Spring::new(0.0, SETTLE);
        at_60.set_target(1.0);
        at_144.set_target(1.0);
        // 100 ms either way: 6 frames of 16.67 ms against 14.4 frames of 6.94 ms, so compare
        // at a common multiple: 50 ms = 3 frames at 60 Hz, and 50 frames of 1 ms.
        for _ in 0..3 {
            at_60.step(Duration::from_micros(16_667));
        }
        for _ in 0..50 {
            at_144.step(Duration::from_millis(1));
        }
        assert!((at_60.value() - at_144.value()).abs() < 1e-3);
    }

    #[test]
    fn a_long_stall_lands_on_the_target_instead_of_exploding() {
        let mut spring = Spring::new(0.0, SETTLE);
        spring.set_target(1.0);
        spring.step(Duration::from_secs(10));
        assert!(spring.is_settled());
        assert_eq!(spring.value(), 1.0);
    }

    #[test]
    fn reversing_mid_flight_keeps_the_value_continuous() {
        let mut spring = Spring::new(0.0, SETTLE);
        spring.set_target(1.0);
        run(
            &mut spring,
            Duration::from_millis(60),
            Duration::from_millis(4),
        );
        let before = spring.value();
        spring.set_target(0.0);
        spring.step(Duration::from_millis(4));
        // Still moving up for a moment on the velocity it had: no jump in either direction.
        assert!((spring.value() - before).abs() < 0.05);
    }
}
