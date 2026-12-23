//! Going out of the way of games and other full-screen programs (ADR 0012).

use std::time::Duration;

use platform::fullscreen;
use platform::window::WindowRef;

use super::Dock;
use super::area::COVER_TIMER;

/// When to look again: games size their window a moment after it opens.
const SECOND_LOOK: Duration = Duration::from_millis(400);

impl Dock {
    fn is_covered(&self) -> bool {
        // The dock belongs to the launchpad, over whatever that is.
        !self.launchpad_open && fullscreen::covers(self.geometry.monitor, self.told_covered)
    }

    /// Before the dock shows for the first time: it may have been started over a game.
    pub(super) fn start_covered(&mut self) {
        self.covered = self.is_covered();
        if self.covered {
            self.log
                .info(format_args!("started under a full-screen program"));
        }
    }

    /// Looks whether a program fills the monitor, now and again shortly.
    pub(super) fn look_for_cover(&mut self, window: WindowRef) {
        self.update_cover(window);
        window.set_timer(COVER_TIMER, SECOND_LOOK);
    }

    pub(super) fn update_cover(&mut self, window: WindowRef) {
        let covered = self.is_covered();
        if covered == self.covered {
            return;
        }
        if covered {
            self.put_back(window);
            self.close_menu(window, false);
            self.close_overflow(window);
            self.close_previews(window);
            self.dismiss_tip(window);
            self.inside = false;
            self.pointer = None;
            self.pressed = None;
            self.hover.set_target(0.0);
            window.set_visible(false);
            self.log
                .info(format_args!("hidden for a full-screen program"));
        } else {
            self.log
                .info(format_args!("back from a full-screen program"));
        }
        self.covered = covered;
        self.watch_switching(window);
        if !covered {
            self.dirty = true;
            self.frame(window);
            // Above the windows that went on top meanwhile, before it shows.
            self.relayout(window);
            self.update_language(window);
            window.set_visible(true);
        }
    }
}
