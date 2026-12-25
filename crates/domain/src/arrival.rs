//! The motion of the card that shows a device has connected or left, from the time since it opened.

use std::f32::consts::PI;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Earphones come out of their case.
    Arrives,
    /// They go back into it.
    Leaves,
}

/// When everything on the card is in its place.
pub const LENGTH: Duration = Duration::from_millis(2500);
/// How many waves there are around the sign.
pub const WAVES: usize = 3;

/// How far a lid that is open leans back, in radians.
const LID_OPEN: f32 = 1.95;
/// Where the heads of earphones point, in radians from outwards: in the case and out of it.
const TURNED_IN: f32 = 2.7;
const TURNED_OUT: f32 = 0.45;

impl Way {
    /// How far the lid of a case has turned, in radians: from closed, 0, to leaning back.
    #[must_use]
    pub fn lid(self, at: Duration) -> f32 {
        LID_OPEN
            * match self {
                Self::Arrives => ease(part(at, 350, 700)),
                Self::Leaves => 1.0 - smooth(part(at, 1680, 620)),
            }
    }

    /// How far an earphone is out of its case: 0 inside, 1 in its place, a little more on the way
    /// there. The second one follows the first.
    #[must_use]
    pub fn rise(self, at: Duration, second: bool) -> f32 {
        let later = if second { 110 } else { 0 };
        match self {
            Self::Arrives => overshoot(part(at, 720 + later, 900), 1.1),
            Self::Leaves => 1.0 - smooth(part(at, 980 + later, 760)),
        }
    }

    /// How far an earphone has turned around its stem, in radians: 0 is with its head outwards. In
    /// the case the heads point inwards, and they come round by the front.
    #[must_use]
    pub fn turn(self, at: Duration, second: bool) -> f32 {
        let later = if second { 110 } else { 0 };
        let out = match self {
            Self::Arrives => smooth(part(at, 1180 + later, 1150)),
            Self::Leaves => 1.0 - smooth(part(at, 300 + later, 900)),
        };
        TURNED_IN + (TURNED_OUT - TURNED_IN) * out
    }

    /// The size of the sign in the middle, from 0 to 1, a little more on the way.
    #[must_use]
    pub fn sign(self, at: Duration) -> f32 {
        match self {
            Self::Arrives => overshoot(part(at, 120, 560), 1.7),
            Self::Leaves => 1.0 - 0.25 * smooth(part(at, 1100, 700)),
        }
    }

    /// How far the wheel of a mouse has rolled, from 0 to 1.
    #[must_use]
    pub fn roll(self, at: Duration) -> f32 {
        match self {
            Self::Arrives => smooth(part(at, 620, 1300)),
            Self::Leaves => 1.0 - smooth(part(at, 200, 900)),
        }
    }

    /// How brightly the sign shows: it goes out as its device leaves.
    #[must_use]
    pub fn light(self, at: Duration) -> f32 {
        match self {
            Self::Arrives => self.sign(at).min(1.0),
            Self::Leaves => 1.0 - 0.6 * smooth(part(at, 1100, 700)),
        }
    }

    /// How far a wave is from the sign, from 0 to 1, and how much of it shows. The waves go away
    /// from a sign that arrives and come back to one that leaves.
    #[must_use]
    pub fn wave(self, at: Duration, number: usize) -> (f32, f32) {
        let later = 330 * number as u64;
        match self {
            Self::Arrives => {
                let part = part(at, 260 + later, 1150);
                let gone = ease(part);
                (gone, if part > 0.0 { 1.0 - gone } else { 0.0 })
            }
            Self::Leaves => {
                let part = part(at, 200 + later, 1000);
                (1.0 - smooth(part), (part * PI).sin().max(0.0) * 0.8)
            }
        }
    }
}

/// How much of the text shows.
#[must_use]
pub fn text(at: Duration) -> f32 {
    ease(part(at, 300, 450))
}

/// The part of `length` milliseconds from `begin` on that has gone.
fn part(at: Duration, begin: u64, length: u64) -> f32 {
    let gone = at.as_secs_f32() * 1000.0 - begin as f32;
    (gone / length as f32).clamp(0.0, 1.0)
}

/// Sets off fast and comes to rest slowly.
fn ease(part: f32) -> f32 {
    1.0 - (1.0 - part).powi(4)
}

/// Sets off and comes to rest slowly.
fn smooth(part: f32) -> f32 {
    part * part * (3.0 - 2.0 * part)
}

/// Like [`ease`], going beyond its end by the more the larger `by` is, and back.
fn overshoot(part: f32, by: f32) -> f32 {
    let left = part - 1.0;
    1.0 + (by + 1.0) * left.powi(3) + by * left.powi(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAYS: [Way; 2] = [Way::Arrives, Way::Leaves];

    fn all(way: Way, at: Duration) -> Vec<f32> {
        let mut all = vec![
            way.lid(at),
            way.sign(at),
            way.light(at),
            way.roll(at),
            text(at),
        ];
        for second in [false, true] {
            all.extend([way.rise(at, second), way.turn(at, second)]);
        }
        // Where a wave is does not matter while it does not show.
        all.extend((0..WAVES).map(|number| way.wave(at, number).1 * 0.1));
        all
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn everything_comes_to_rest_in_time() {
        for way in WAYS {
            assert_eq!(all(way, LENGTH), all(way, LENGTH * 2));
            assert!((0..WAVES).all(|number| near(way.wave(LENGTH, number).1, 0.0)));
        }
    }

    #[test]
    fn leaving_begins_where_arriving_ends_and_ends_where_it_began() {
        for (one, other) in [(Way::Arrives, Way::Leaves), (Way::Leaves, Way::Arrives)] {
            let (end, begin) = (LENGTH, Duration::ZERO);
            assert!(near(one.lid(end), other.lid(begin)));
            assert!(near(one.roll(end), other.roll(begin)));
            for second in [false, true] {
                assert!(near(one.rise(end, second), other.rise(begin, second)));
                assert!(near(one.turn(end, second), other.turn(begin, second)));
            }
        }
    }

    #[test]
    fn nothing_jumps() {
        for way in WAYS {
            let mut before = all(way, Duration::ZERO);
            for frame in 1..=320 {
                let now = all(way, Duration::from_millis(8) * frame);
                for (a, b) in before.iter().zip(&now) {
                    assert!((a - b).abs() < 0.12, "{way:?}: {a} to {b} in frame {frame}");
                }
                before = now;
            }
        }
    }

    #[test]
    fn the_lid_is_never_in_the_way() {
        for way in WAYS {
            for at in (0..2500).map(Duration::from_millis) {
                for second in [false, true] {
                    if way.rise(at, second) > 0.15 {
                        assert!(way.lid(at) > PI / 2.0, "{way:?} at {at:?}");
                    }
                    if way.rise(at, second) < 0.6 {
                        assert!(way.turn(at, second) > TURNED_IN - 0.35, "{way:?} at {at:?}");
                    }
                }
            }
        }
    }
}
