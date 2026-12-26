//! Where windows were for each set of monitors (ADR 0028).

use std::collections::HashMap;
use std::hash::Hash;

/// Sets of monitors remembered; the one not used for longest goes first.
const MOST_SETUPS: usize = 8;
/// Windows remembered for one of them.
const MOST_WINDOWS: usize = 256;

/// `S` names a set of monitors, `W` a window and `P` its place.
#[derive(Debug, Clone)]
pub struct Places<S, W, P> {
    /// The one in use last.
    setups: Vec<(S, HashMap<W, P>)>,
}

impl<S, W, P> Default for Places<S, W, P> {
    fn default() -> Self {
        Self { setups: Vec::new() }
    }
}

impl<S: PartialEq, W: Eq + Hash, P> Places<S, W, P> {
    /// Remembers where the windows are now. Those that have closed are forgotten.
    pub fn note(&mut self, setup: S, windows: impl IntoIterator<Item = (W, P)>) {
        self.setups.retain(|(known, _)| *known != setup);
        if self.setups.len() == MOST_SETUPS {
            self.setups.remove(0);
        }
        let windows = windows.into_iter().take(MOST_WINDOWS).collect();
        self.setups.push((setup, windows));
    }

    /// Where the windows were when `setup` was last in use; nothing when it never was.
    #[must_use]
    pub fn of(&self, setup: &S) -> Option<&HashMap<W, P>> {
        let found = self.setups.iter().find(|(known, _)| known == setup);
        found.map(|(_, windows)| windows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_set_of_monitors_has_its_own_places() {
        let mut places = Places::default();
        places.note("both", [(1, "right"), (2, "left")]);
        places.note("one", [(1, "left")]);
        assert_eq!(places.of(&"both").unwrap()[&1], "right");
        assert_eq!(places.of(&"one").unwrap()[&1], "left");
        assert!(places.of(&"other").is_none());
    }

    #[test]
    fn closed_windows_and_old_sets_are_forgotten() {
        let mut places = Places::default();
        places.note(0, [(1, ()), (2, ())]);
        places.note(0, [(2, ())]);
        assert_eq!(places.of(&0).unwrap().len(), 1);
        for setup in 1..=MOST_SETUPS {
            places.note(setup, [(2, ())]);
        }
        assert!(places.of(&0).is_none());
        assert!(places.of(&1).is_some());
    }
}
