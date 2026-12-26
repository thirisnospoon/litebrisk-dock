//! The dock's own Alt+Tab (ADR 0013): live pictures of the open windows, the last used first.
//! Its window exists only while it is open.

mod layout;
mod view;

use std::rc::Rc;
use std::time::Duration;

use domain::switching::Command;
use platform::apps::WindowId;
use platform::monitor::Monitor;
use platform::shell::Pixels;
use platform::taken_keys;
use platform::window::{Options, Window};
use store::Log;

use crate::product;
use view::View;

/// How long Alt+Tab is held before the pictures show; a shorter press only switches.
pub(super) const OPEN_AFTER: Duration = Duration::from_millis(120);

/// A window that can be switched to.
pub(super) struct Candidate {
    pub(super) id: WindowId,
    pub(super) icon: Option<Pixels>,
}

/// What can be switched to, the last used first.
pub(super) struct Opening {
    pub(super) monitor: Monitor,
    pub(super) windows: Vec<Candidate>,
    /// The first one is in front now.
    pub(super) in_front: bool,
}

/// The switch before its pictures show.
struct Pending {
    opening: Opening,
    selected: usize,
}

pub(super) struct Switcher {
    pending: Option<Pending>,
    /// Chosen before the pictures showed.
    chosen: Option<WindowId>,
    window: Option<Window<View>>,
    log: Rc<Log>,
}

impl Switcher {
    pub(super) fn new(log: Rc<Log>) -> Self {
        Self {
            pending: None,
            chosen: None,
            window: None,
            log,
        }
    }

    /// Whether a switch goes on. The pictures of one that ended may still be leaving.
    pub(super) fn is_choosing(&self) -> bool {
        self.pending.is_some()
            || self
                .window
                .as_ref()
                .is_some_and(|window| window.with(|view, _| view.is_choosing()).unwrap_or(false))
    }

    /// Starts a switch with its first step already made.
    pub(super) fn begin(&mut self, opening: Opening, forward: bool) {
        self.window = None;
        let count = opening.windows.len();
        if count == 0 {
            return;
        }
        let selected = match (forward, opening.in_front) {
            (true, true) => 1 % count,
            (true, false) => 0,
            (false, _) => count - 1,
        };
        self.pending = Some(Pending { opening, selected });
    }

    pub(super) fn command(&mut self, command: Command) {
        if let Some(window) = &self.window {
            window.with(|view, window| view.command(window, command));
            return;
        }
        let Some(pending) = &mut self.pending else {
            return;
        };
        let count = pending.opening.windows.len();
        match command {
            Command::Next | Command::Right => pending.selected = (pending.selected + 1) % count,
            Command::Previous | Command::Left => {
                pending.selected = (pending.selected + count - 1) % count;
            }
            // Nothing is shown yet that these could be about.
            Command::Up | Command::Down | Command::Close => {}
            Command::Choose => {
                self.chosen = Some(pending.opening.windows[pending.selected].id);
                self.pending = None;
            }
            Command::Cancel => self.pending = None,
        }
    }

    /// The window to turn to after a press too short for the pictures.
    pub(super) fn take_chosen(&mut self) -> Option<WindowId> {
        self.chosen.take()
    }

    /// The time before the pictures show is over.
    pub(super) fn show(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        if !taken_keys::alt_held() {
            // Its release was not heard, or it would have chosen by now.
            return;
        }
        let options = Options {
            class: product::SWITCHER_CLASS,
            title: product::SWITCHER_TITLE,
            topmost: true,
            tool: true,
            no_activate: true,
            composited: true,
            click_through: false,
        };
        let Pending { opening, selected } = pending;
        let log = Rc::clone(&self.log);
        match Window::create(options, |window| View::new(window, opening, selected, log)) {
            Ok(window) => {
                window.with(View::start);
                self.window = Some(window);
            }
            Err(error) => self.log.error(format_args!("switcher: {error}")),
        }
    }

    /// Ends the switch without turning to another window.
    pub(super) fn cancel(&mut self) {
        self.pending = None;
        if self.is_choosing() {
            self.command(Command::Cancel);
        }
    }

    /// Makes one frame if anything changed, and destroys the window once it has closed.
    /// Returns whether it drew, and whether the pointer ended the switch.
    pub(super) fn frame(&mut self) -> (bool, bool) {
        let Some((drew, clicked, closed)) = self.window.as_ref().and_then(|window| {
            window.with(|view, window| {
                let drew = view.frame(window);
                (drew, view.take_clicked(), view.is_closed())
            })
        }) else {
            return (false, false);
        };
        if closed {
            self.window = None;
        }
        (drew, clicked)
    }
}
