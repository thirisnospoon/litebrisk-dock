//! Which keys switch windows: Alt+Tab, and what is pressed until Alt is let go (ADR 0013).

/// What a key asks the switcher to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Next,
    Previous,
    Left,
    Right,
    Up,
    Down,
    /// Closes the selected window.
    Close,
    /// Turns to the selected window.
    Choose,
    Cancel,
}

/// The keys that mean something here. No other key is told apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Tab,
    Alt,
    Enter,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Q,
    Other,
}

/// A key going down or up, and what was held then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stroke {
    pub key: Key,
    pub down: bool,
    pub alt: bool,
    pub shift: bool,
    /// Ctrl or the Windows key.
    pub other: bool,
}

/// What becomes of a stroke.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Answer {
    pub command: Option<Command>,
    /// Programs do not get the key.
    pub taken: bool,
}

/// Follows the strokes of one switch after another.
#[derive(Debug, Default)]
pub struct Switching {
    open: bool,
    /// Keys whose going down was taken: their going up is too.
    held: Vec<Key>,
}

impl Switching {
    /// The switch ended by other means, such as a click.
    pub fn end(&mut self) {
        self.open = false;
    }

    /// `ready` when a new switch may begin.
    pub fn stroke(&mut self, stroke: Stroke, ready: bool) -> Answer {
        if !stroke.down {
            return self.up(stroke.key);
        }
        if !self.open && !(stroke.key == Key::Tab && stroke.alt && !stroke.other && ready) {
            return Answer::default();
        }
        if !stroke.alt {
            // Alt was let go unheard.
            self.open = false;
            return Answer {
                command: Some(Command::Cancel),
                taken: false,
            };
        }
        let command = match stroke.key {
            Key::Tab if stroke.shift => Command::Previous,
            Key::Tab => Command::Next,
            Key::Left => Command::Left,
            Key::Right => Command::Right,
            Key::Up => Command::Up,
            Key::Down => Command::Down,
            Key::Q => Command::Close,
            Key::Enter => Command::Choose,
            Key::Escape => Command::Cancel,
            Key::Alt | Key::Other => return Answer::default(),
        };
        self.open = !matches!(command, Command::Choose | Command::Cancel);
        if !self.held.contains(&stroke.key) {
            self.held.push(stroke.key);
        }
        Answer {
            command: Some(command),
            taken: true,
        }
    }

    fn up(&mut self, key: Key) -> Answer {
        if key == Key::Alt {
            let command = std::mem::take(&mut self.open).then_some(Command::Choose);
            return Answer {
                command,
                taken: false,
            };
        }
        let held = self.held.iter().position(|&held| held == key);
        if let Some(index) = held {
            self.held.swap_remove(index);
        }
        Answer {
            command: None,
            taken: held.is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSED: Answer = Answer {
        command: None,
        taken: false,
    };

    fn down(key: Key) -> Stroke {
        Stroke {
            key,
            down: true,
            alt: true,
            shift: false,
            other: false,
        }
    }

    fn up(key: Key) -> Stroke {
        Stroke {
            down: false,
            ..down(key)
        }
    }

    fn taken(command: Command) -> Answer {
        Answer {
            command: Some(command),
            taken: true,
        }
    }

    #[test]
    fn alt_tab_steps_and_letting_go_chooses_once() {
        let mut keys = Switching::default();
        assert_eq!(keys.stroke(down(Key::Tab), true), taken(Command::Next));
        assert_eq!(
            keys.stroke(up(Key::Tab), true),
            Answer {
                command: None,
                taken: true
            }
        );
        let back = Stroke {
            shift: true,
            ..down(Key::Tab)
        };
        assert_eq!(keys.stroke(back, true), taken(Command::Previous));
        let chosen = keys.stroke(up(Key::Alt), true);
        assert_eq!(chosen.command, Some(Command::Choose));
        assert!(!chosen.taken, "programs hear that Alt is up");
        assert_eq!(keys.stroke(up(Key::Alt), true), PASSED);
    }

    #[test]
    fn keys_pass_while_nothing_is_switched() {
        let mut keys = Switching::default();
        for key in [Key::Q, Key::Enter, Key::Escape, Key::Left, Key::Other] {
            assert_eq!(keys.stroke(down(key), true), PASSED);
            assert_eq!(keys.stroke(up(key), true), PASSED);
        }
        let plain = Stroke {
            alt: false,
            ..down(Key::Tab)
        };
        let with_ctrl = Stroke {
            other: true,
            ..down(Key::Tab)
        };
        assert_eq!(keys.stroke(plain, true), PASSED);
        assert_eq!(keys.stroke(with_ctrl, true), PASSED);
        assert_eq!(keys.stroke(down(Key::Tab), false), PASSED);
    }

    #[test]
    fn other_keys_pass_during_a_switch() {
        let mut keys = Switching::default();
        keys.stroke(down(Key::Tab), true);
        assert_eq!(keys.stroke(down(Key::Other), true), PASSED);
        assert_eq!(keys.stroke(down(Key::Q), true), taken(Command::Close));
        // A busy dock does not end a switch that has begun.
        assert_eq!(keys.stroke(down(Key::Right), false), taken(Command::Right));
    }

    #[test]
    fn escape_ends_it_and_its_release_is_taken_too() {
        let mut keys = Switching::default();
        keys.stroke(down(Key::Tab), true);
        assert_eq!(keys.stroke(down(Key::Escape), true), taken(Command::Cancel));
        assert!(keys.stroke(up(Key::Escape), true).taken);
        assert!(keys.stroke(up(Key::Tab), true).taken);
        assert_eq!(keys.stroke(up(Key::Alt), true), PASSED);
    }

    #[test]
    fn a_release_of_alt_not_heard_cancels() {
        let mut keys = Switching::default();
        keys.stroke(down(Key::Tab), true);
        let typed = Stroke {
            alt: false,
            ..down(Key::Other)
        };
        let answer = keys.stroke(typed, true);
        assert_eq!(answer.command, Some(Command::Cancel));
        assert!(!answer.taken);
        assert_eq!(keys.stroke(typed, true), PASSED);
    }

    #[test]
    fn a_click_ends_it() {
        let mut keys = Switching::default();
        keys.stroke(down(Key::Tab), true);
        keys.end();
        assert_eq!(keys.stroke(up(Key::Alt), true), PASSED);
    }
}
