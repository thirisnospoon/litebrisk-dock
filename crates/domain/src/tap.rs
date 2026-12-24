//! A key pressed and let go with no other key in between.

/// Follows one key, such as the Windows key, among all the others.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tap {
    alone: bool,
}

impl Tap {
    /// The key went down, or repeats while held. `combined` when it joins keys already held.
    ///
    /// Only the last key pressed repeats, so after another key this is a new press, even when
    /// the release before it was never seen.
    pub fn down(&mut self, combined: bool) {
        self.alone = !combined;
    }

    /// Another key was used. Its release counts too: Windows keeps the press of its own
    /// shortcuts, as Win+P, from other programs and lets the release through.
    pub fn other_used(&mut self) {
        self.alone = false;
    }

    /// The key was let go. Returns whether that was a tap.
    pub fn up(&mut self) -> bool {
        std::mem::take(&mut self.alone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_alone_is_a_tap_once() {
        let mut tap = Tap::default();
        tap.down(false);
        assert!(tap.up());
        assert!(!tap.up());
    }

    #[test]
    fn a_held_key_that_repeats_is_one_tap() {
        let mut tap = Tap::default();
        tap.down(false);
        tap.down(false);
        assert!(tap.up());
        assert!(!tap.up());
    }

    #[test]
    fn a_combination_is_not_a_tap() {
        let mut tap = Tap::default();
        tap.down(false);
        tap.other_used();
        assert!(!tap.up());
        tap.down(true);
        assert!(!tap.up());
    }

    #[test]
    fn a_lost_release_does_not_spoil_the_next_tap() {
        let mut tap = Tap::default();
        tap.down(false);
        tap.other_used();
        tap.down(false);
        assert!(tap.up());
    }
}
