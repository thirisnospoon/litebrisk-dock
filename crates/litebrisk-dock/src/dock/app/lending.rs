//! The focus lent to the program of a tray icon while its menu is open (ADR 0006). The program
//! takes it as it opens the menu, and the hidden icons stay open meanwhile.

use std::time::{Duration, Instant};

use platform::input;
use platform::tray::{InFront, MenuOwner};
use platform::window::WindowRef;

use super::Dock;

pub(super) const LENDING_TIMER: usize = 20;
const LOOK_EVERY: Duration = Duration::from_millis(60);
/// How long after the press the program may take the focus, and how long after that its menu
/// may take to show.
const PATIENCE: Duration = Duration::from_secs(1);
/// A click that closes the menu takes a moment to bring the window under it to the front.
const QUIET_LOOKS: u32 = 3;

#[derive(Debug)]
pub(super) struct Lending {
    owner: MenuOwner,
    /// When the icon was pressed, then when its program took the focus.
    since: Instant,
    menu_seen: bool,
    quiet: u32,
}

/// What becomes of the hidden icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Wait,
    /// The menu has closed: the dock takes the focus back.
    TakeBack,
    /// The user is elsewhere.
    Close,
}

impl Lending {
    pub(super) fn new(owner: MenuOwner, now: Instant) -> Self {
        Self {
            owner,
            since: now,
            menu_seen: false,
            quiet: 0,
        }
    }

    fn look(&mut self, front: InFront, now: Instant) -> Next {
        if front != InFront::Nothing {
            self.quiet = 0;
        }
        match front {
            InFront::Menu => {
                self.menu_seen = true;
                Next::Wait
            }
            InFront::Window | InFront::Another => Next::Close,
            InFront::Nothing if self.menu_seen => {
                self.quiet += 1;
                if self.quiet < QUIET_LOOKS {
                    Next::Wait
                } else {
                    Next::TakeBack
                }
            }
            // It may show a menu that is not seen as one; taking the focus would close it.
            InFront::Nothing if now.duration_since(self.since) >= PATIENCE => Next::Close,
            InFront::Nothing => Next::Wait,
        }
    }
}

impl Dock {
    /// The dock is no longer the active window. Returns whether that is for an icon's menu.
    pub(super) fn lend_focus(&mut self, window: WindowRef) -> bool {
        let now = Instant::now();
        let open = self.notifications_open();
        let Some(lending) = &mut self.notifications.lending else {
            return false;
        };
        if !open || now.duration_since(lending.since) >= PATIENCE {
            self.notifications.lending = None;
            return false;
        }
        lending.since = now;
        window.set_timer(LENDING_TIMER, LOOK_EVERY);
        true
    }

    pub(super) fn end_lending(&mut self, window: WindowRef) {
        if self.notifications.lending.take().is_some() {
            window.kill_timer(LENDING_TIMER);
        }
    }

    pub(super) fn lending_due(&mut self, window: WindowRef) {
        let Some(lending) = &mut self.notifications.lending else {
            return window.kill_timer(LENDING_TIMER);
        };
        let front = lending.owner.in_front();
        match lending.look(front, Instant::now()) {
            Next::Wait => {}
            Next::Close => self.close_overflow(window),
            Next::TakeBack => {
                // The last key or click was the program's, so Windows may refuse at first.
                if window.activate() || (input::send_no_key() && window.activate()) {
                    // What was chosen in the menu may open a window a moment later.
                    if let Some(lending) = &self.notifications.lending {
                        lending.owner.allow_forward();
                    }
                } else {
                    self.close_overflow(window);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looks(fronts: &[InFront]) -> Vec<Next> {
        let start = Instant::now();
        let mut lending = Lending::new(MenuOwner::default(), start);
        fronts
            .iter()
            .zip(0..)
            .map(|(&front, step)| lending.look(front, start + LOOK_EVERY * step))
            .collect()
    }

    #[test]
    fn the_focus_comes_back_once_the_menu_has_closed() {
        use InFront::{Menu, Nothing};
        let seen = looks(&[Nothing, Menu, Menu, Nothing, Nothing, Nothing]);
        assert_eq!(seen[..5], [Next::Wait; 5]);
        assert_eq!(seen[5], Next::TakeBack);
        // From one menu to the next.
        let seen = looks(&[Menu, Nothing, Nothing, Menu, Nothing, Nothing]);
        assert_eq!(seen, [Next::Wait; 6]);
    }

    #[test]
    fn a_window_in_front_closes_the_icons() {
        for front in [InFront::Window, InFront::Another] {
            assert_eq!(looks(&[front]), [Next::Close]);
            assert_eq!(
                looks(&[InFront::Menu, InFront::Nothing, front])[2],
                Next::Close
            );
        }
    }

    #[test]
    fn a_menu_never_seen_does_not_lose_the_focus_to_the_dock() {
        let seen = looks(&[InFront::Nothing; 30]);
        let first = seen.iter().find(|&&next| next != Next::Wait);
        assert_eq!(first, Some(&Next::Close));
    }
}
