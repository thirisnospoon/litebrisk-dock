//! Alt+Shift or Ctrl+Shift, pressed with nothing else, which turns to the next keyboard layout
//! (ADR 0019).

/// The keys that mean something here. No other key is told apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Alt or Ctrl, whichever is in the chord.
    Hold,
    Shift,
    Other,
}

/// A key going down or up, and what was held just before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stroke {
    pub key: Key,
    pub down: bool,
    /// The key itself: it repeats.
    pub again: bool,
    /// The other key of the chord.
    pub partner: bool,
    /// A modifier that is not in the chord.
    pub other: bool,
}

/// Tells the chord from longer combinations, as Alt+Shift+Tab, that begin with it.
#[derive(Debug, Default)]
pub struct Chord {
    /// Both keys are down, and letting one go is the chord.
    armed: bool,
    /// Another key was used since the first of the two went down.
    spoiled: bool,
}

impl Chord {
    /// Returns whether this ends the chord. With one key still held, the other can go down for
    /// the next one. `ready` when the dock answers.
    pub fn stroke(&mut self, stroke: Stroke, ready: bool) -> bool {
        match stroke.key {
            Key::Other => {
                if stroke.down {
                    self.armed = false;
                    self.spoiled = true;
                }
            }
            Key::Hold | Key::Shift if !stroke.down => {
                return std::mem::take(&mut self.armed);
            }
            Key::Hold | Key::Shift if stroke.again => {}
            Key::Hold | Key::Shift => {
                if !stroke.partner {
                    self.spoiled = false;
                }
                self.armed = stroke.partner && !self.spoiled && !stroke.other && ready;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presses and releases keys and counts the chords.
    #[derive(Default)]
    struct Keyboard {
        chord: Chord,
        hold: bool,
        shift: bool,
        other: bool,
    }

    impl Keyboard {
        fn turns(&mut self, strokes: &[(Key, bool)]) -> usize {
            let count = strokes.iter().filter(|&&(key, down)| {
                let (again, partner) = match key {
                    Key::Hold => (self.hold, self.shift),
                    Key::Shift => (self.shift, self.hold),
                    Key::Other => (false, false),
                };
                match key {
                    Key::Hold => self.hold = down,
                    Key::Shift => self.shift = down,
                    Key::Other => {}
                }
                let stroke = Stroke {
                    key,
                    down,
                    again,
                    partner,
                    other: self.other,
                };
                self.chord.stroke(stroke, true)
            });
            count.count()
        }
    }

    const HOLD: (Key, bool) = (Key::Hold, true);
    const HOLD_UP: (Key, bool) = (Key::Hold, false);
    const SHIFT: (Key, bool) = (Key::Shift, true);
    const SHIFT_UP: (Key, bool) = (Key::Shift, false);
    const OTHER: (Key, bool) = (Key::Other, true);
    const OTHER_UP: (Key, bool) = (Key::Other, false);

    #[test]
    fn either_order_turns_once() {
        for strokes in [
            [HOLD, SHIFT, SHIFT_UP, HOLD_UP],
            [HOLD, SHIFT, HOLD_UP, SHIFT_UP],
            [SHIFT, HOLD, SHIFT_UP, HOLD_UP],
            [SHIFT, HOLD, HOLD_UP, SHIFT_UP],
        ] {
            assert_eq!(Keyboard::default().turns(&strokes), 1);
        }
    }

    #[test]
    fn each_tap_with_the_other_held_turns_once_more() {
        let strokes = [
            HOLD, HOLD, SHIFT, SHIFT, SHIFT_UP, SHIFT, SHIFT_UP, SHIFT, SHIFT_UP, HOLD_UP,
        ];
        assert_eq!(Keyboard::default().turns(&strokes), 3);
    }

    #[test]
    fn longer_combinations_do_not_turn() {
        for strokes in [
            vec![HOLD, SHIFT, OTHER, OTHER_UP, SHIFT_UP, HOLD_UP],
            // Alt+Tab, then back with Shift, which is let go and pressed again.
            vec![
                HOLD, OTHER, OTHER_UP, SHIFT, SHIFT_UP, SHIFT, SHIFT_UP, HOLD_UP,
            ],
            vec![SHIFT, OTHER, HOLD, HOLD_UP, SHIFT_UP],
            vec![HOLD, HOLD_UP, SHIFT, SHIFT_UP],
        ] {
            assert_eq!(Keyboard::default().turns(&strokes), 0, "{strokes:?}");
        }
    }

    #[test]
    fn a_key_typed_before_spoils_nothing() {
        let strokes = [OTHER, HOLD, OTHER_UP, SHIFT, SHIFT_UP, HOLD_UP];
        assert_eq!(Keyboard::default().turns(&strokes), 1);
    }

    #[test]
    fn it_passes_with_another_modifier_or_when_the_dock_does_not_answer() {
        let mut keyboard = Keyboard {
            other: true,
            ..Keyboard::default()
        };
        assert_eq!(keyboard.turns(&[HOLD, SHIFT, SHIFT_UP, HOLD_UP]), 0);
        let shift = Stroke {
            key: Key::Shift,
            down: true,
            again: false,
            partner: true,
            other: false,
        };
        let mut chord = Chord::default();
        assert!(!chord.stroke(shift, false));
        let up = Stroke {
            down: false,
            again: true,
            ..shift
        };
        assert!(!chord.stroke(up, true));
    }
}
