//! One dock taking over from another without the screen changing (ADR 0014): both ends of it.

use std::time::Duration;

use platform::event_loop;
use platform::window::{Event, WindowRef};

use super::Dock;
use crate::changeover::{EXIT_REPLACED, Request};
use crate::dock::FRAME_LIMIT;

pub(super) const ARRIVE_TIMER: usize = 11;
pub(super) const LEAVE_TIMER: usize = 12;
/// How long a new dock waits for the tray icons before it shows without them.
const ARRIVE_LIMIT: Duration = Duration::from_secs(1);
/// How long a dock that has yielded waits to be asked to leave.
const LEAVE_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Changeover {
    #[default]
    None,
    /// Hidden, behind the dock it replaces.
    Arriving,
    /// Only a picture and the screen edge are left.
    Yielded,
}

impl Changeover {
    pub(super) fn is_arriving(self) -> bool {
        self == Self::Arriving
    }

    pub(super) fn has_yielded(self) -> bool {
        self == Self::Yielded
    }
}

impl Dock {
    /// Has the other dock let go of what only one can have. Ends this one and returns false when
    /// that dock does not answer: it goes on, or the supervisor starts another.
    pub(super) fn replace_other(&mut self, window: WindowRef) -> bool {
        if !Request::Yield.send(window) {
            self.log
                .error(format_args!("the dock to replace does not answer"));
            self.taskbar = None;
            event_loop::quit(1);
            return false;
        }
        self.changeover = Changeover::Arriving;
        window.set_timer(ARRIVE_TIMER, ARRIVE_LIMIT);
        true
    }

    /// Shows this dock once it looks like the one it replaces: with every icon, and still.
    pub(crate) fn arrive_when_ready(&mut self, window: WindowRef) {
        if self.changeover.is_arriving()
            && !self.dirty
            && self.is_settled()
            && self.knows_first_look()
            && self.notifications.knows_tray()
        {
            self.arrive(window);
        }
    }

    pub(super) fn arrive(&mut self, window: WindowRef) {
        window.kill_timer(ARRIVE_TIMER);
        if !self.changeover.is_arriving() {
            return;
        }
        window.set_visible(!self.covered);
        // The other one goes when this one is on the screen.
        event_loop::wait_for_frame(FRAME_LIMIT);
        if !Request::Leave.send(window) {
            self.log
                .warn(format_args!("the dock before did not leave by itself"));
        }
        self.changeover = Changeover::None;
        self.reserve_edge();
        self.log.info(format_args!("took over"));
    }

    pub(super) fn asked(&mut self, window: WindowRef, what: usize) {
        if Request::from_number(what) == Some(Request::Yield) && !self.changeover.is_arriving() {
            self.yield_to_other(window);
        }
    }

    fn yield_to_other(&mut self, window: WindowRef) {
        self.close_menu(window, false);
        self.close_overflow(window);
        self.close_previews(window);
        self.changeover = Changeover::Yielded;
        self.notifications.host = None;
        self.notifications.stop_watching_keys();
        self.taken_keys = None;
        self.minimizing = None;
        self.wallpaper.leave(false, &self.log);
        self.drops = None;
        self.watch = None;
        self.windows = None;
        window.set_timer(LEAVE_TIMER, LEAVE_LIMIT);
        self.log.info(format_args!("yielded to another dock"));
    }

    /// What is left to do once another dock has everything else.
    pub(super) fn respond_yielded(&mut self, window: WindowRef, event: Event) {
        match event {
            Event::Asked(what) if Request::from_number(what) == Some(Request::Leave) => {
                self.appbar = None;
                window.set_visible(false);
                self.leave(i32::from(EXIT_REPLACED));
            }
            // The other one is gone; the supervisor starts a new one.
            Event::Timer(LEAVE_TIMER) => self.leave(1),
            Event::SessionEnd { ending: true } => self.leave(1),
            Event::CloseRequested => self.exit(),
            _ => {}
        }
    }

    /// Ends the loop with the taskbar as it is.
    fn leave(&mut self, code: i32) {
        self.taskbar = None;
        self.animation = None;
        self.log.info(format_args!("dock left"));
        event_loop::quit(code);
    }
}
