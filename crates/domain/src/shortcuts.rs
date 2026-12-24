//! Which keys reach the dock with the Windows key held: 1 to 9 and T (ADR 0016), and the space
//! bar (ADR 0019).

/// What a shortcut asks of the dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    /// Opens the app at this place, counted from 0; `another` for one more window.
    App { place: usize, another: bool },
    /// Gives the dock the keyboard, or moves on to the next icon.
    Focus,
    /// Turns to the next keyboard layout, or the one before.
    Layout { forward: bool },
}

/// The keys that mean something here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// 1 to 9.
    Digit(u8),
    T,
    Space,
}

/// A key going down or up, and what was held then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stroke {
    pub key: Key,
    pub down: bool,
    pub windows: bool,
    pub shift: bool,
    /// Ctrl or Alt.
    pub other: bool,
}

/// What becomes of a stroke.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Answer {
    pub shortcut: Option<Shortcut>,
    /// Programs do not get the key.
    pub taken: bool,
}

#[derive(Debug)]
pub struct Shortcuts {
    /// 1 to 9 and T are for the dock.
    apps: bool,
    /// The space bar is.
    layouts: bool,
    /// Keys whose going down was taken: they repeat, and their going up is taken too.
    held: Vec<Key>,
}

impl Shortcuts {
    #[must_use]
    pub fn new(apps: bool, layouts: bool) -> Self {
        Self {
            apps,
            layouts,
            held: Vec::new(),
        }
    }

    /// `ready` when the dock answers; the keys go to Windows when it does not.
    pub fn stroke(&mut self, stroke: Stroke, ready: bool) -> Answer {
        let held = self.held.iter().position(|&held| held == stroke.key);
        if !stroke.down {
            if let Some(index) = held {
                self.held.swap_remove(index);
            }
            return Answer {
                shortcut: None,
                taken: held.is_some(),
            };
        }
        if !stroke.windows || stroke.other {
            return Answer::default();
        }
        if held.is_some() {
            // Repeating would open and minimize an app in turn.
            return Answer {
                shortcut: None,
                taken: true,
            };
        }
        let shortcut = match stroke.key {
            _ if !ready => return Answer::default(),
            Key::Space if self.layouts => Shortcut::Layout {
                forward: !stroke.shift,
            },
            Key::Space => return Answer::default(),
            _ if !self.apps => return Answer::default(),
            Key::Digit(digit @ 1..=9) => Shortcut::App {
                place: usize::from(digit - 1),
                another: stroke.shift,
            },
            Key::T if !stroke.shift => Shortcut::Focus,
            Key::Digit(_) | Key::T => return Answer::default(),
        };
        self.held.push(stroke.key);
        Answer {
            shortcut: Some(shortcut),
            taken: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn down(key: Key) -> Stroke {
        Stroke {
            key,
            down: true,
            windows: true,
            shift: false,
            other: false,
        }
    }

    fn up(key: Key) -> Stroke {
        Stroke {
            down: false,
            // The Windows key may be let go first.
            windows: false,
            ..down(key)
        }
    }

    #[test]
    fn a_held_digit_opens_once_and_is_never_seen_by_programs() {
        let mut keys = Shortcuts::new(true, true);
        let first = keys.stroke(down(Key::Digit(3)), true);
        let app = Shortcut::App {
            place: 2,
            another: false,
        };
        assert_eq!((first.shortcut, first.taken), (Some(app), true));
        let again = keys.stroke(down(Key::Digit(3)), true);
        assert_eq!((again.shortcut, again.taken), (None, true));
        assert!(keys.stroke(up(Key::Digit(3)), true).taken);
        assert!(!keys.stroke(up(Key::Digit(3)), true).taken);
    }

    #[test]
    fn shift_asks_for_another_window() {
        let stroke = Stroke {
            shift: true,
            ..down(Key::Digit(1))
        };
        let app = Shortcut::App {
            place: 0,
            another: true,
        };
        assert_eq!(
            Shortcuts::new(true, true).stroke(stroke, true).shortcut,
            Some(app)
        );
    }

    #[test]
    fn space_turns_to_the_next_layout_and_with_shift_back() {
        let mut keys = Shortcuts::new(false, true);
        for shift in [false, true] {
            let stroke = Stroke {
                shift,
                ..down(Key::Space)
            };
            let answer = keys.stroke(stroke, true);
            let turn = Shortcut::Layout { forward: !shift };
            assert_eq!((answer.shortcut, answer.taken), (Some(turn), true));
            assert!(keys.stroke(up(Key::Space), true).taken);
        }
    }

    #[test]
    fn what_is_not_for_the_dock_passes() {
        let mut layouts = Shortcuts::new(false, true);
        for key in [Key::Digit(1), Key::T] {
            assert_eq!(layouts.stroke(down(key), true), Answer::default());
        }
        let mut apps = Shortcuts::new(true, false);
        assert_eq!(apps.stroke(down(Key::Space), true), Answer::default());
    }

    #[test]
    fn typing_and_other_combinations_pass() {
        let mut keys = Shortcuts::new(true, true);
        for key in [Key::Digit(1), Key::T, Key::Space] {
            let plain = Stroke {
                windows: false,
                ..down(key)
            };
            let other = Stroke {
                other: true,
                ..down(key)
            };
            assert_eq!(keys.stroke(plain, true), Answer::default());
            assert_eq!(keys.stroke(other, true), Answer::default());
            assert_eq!(keys.stroke(down(key), false), Answer::default());
        }
        assert_eq!(keys.stroke(down(Key::Digit(0)), true), Answer::default());
        assert!(!keys.stroke(up(Key::T), true).taken);
    }
}
