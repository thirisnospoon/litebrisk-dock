//! Pages from wheel turns. A mouse wheel turns a page a notch. A touchpad sends many small
//! turns, and more while it glides to a stop: one gesture turns one page.

use std::time::{Duration, Instant};

const NOTCH: i32 = 120;
/// A silence this long ends a gesture.
const PAUSE: Duration = Duration::from_millis(160);

#[derive(Debug, Default)]
pub(super) struct Wheel {
    turned: i32,
    /// This gesture has turned its page.
    spent: bool,
    last: Option<Instant>,
}

impl Wheel {
    /// How many pages a turn by `delta` at `now` moves on, negative for back.
    pub(super) fn turn(&mut self, delta: i32, now: Instant) -> i32 {
        if self.last.is_none_or(|last| now - last > PAUSE) {
            self.turned = 0;
            self.spent = false;
        }
        self.last = Some(now);
        if delta % NOTCH == 0 {
            return delta.signum();
        }
        if self.spent {
            return 0;
        }
        self.turned += delta;
        if self.turned.abs() < NOTCH {
            return 0;
        }
        self.spent = true;
        self.turned.signum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_notch_of_a_mouse_wheel_turns_a_page() {
        let (mut wheel, now) = (Wheel::default(), Instant::now());
        assert_eq!(wheel.turn(120, now), 1);
        assert_eq!(wheel.turn(120, now), 1);
        assert_eq!(wheel.turn(-120, now), -1);
        assert_eq!(wheel.turn(0, now), 0);
    }

    #[test]
    fn a_touchpad_gesture_turns_one_page() {
        let (mut wheel, start) = (Wheel::default(), Instant::now());
        let step = Duration::from_millis(10);
        let gesture = |wheel: &mut Wheel, from: Instant, delta: i32| -> i32 {
            (0..60).map(|i| wheel.turn(delta, from + step * i)).sum()
        };
        assert_eq!(gesture(&mut wheel, start, 17), 1);
        let later = start + Duration::from_secs(2);
        assert_eq!(gesture(&mut wheel, later, -17), -1);
    }

    #[test]
    fn a_light_touch_turns_nothing_and_is_forgotten() {
        let (mut wheel, start) = (Wheel::default(), Instant::now());
        assert_eq!(wheel.turn(100, start), 0);
        assert_eq!(wheel.turn(100, start + Duration::from_secs(1)), 0);
    }
}
