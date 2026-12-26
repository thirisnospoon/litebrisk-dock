//! The panel a click on the clock opens: the month, the day's events and the weather
//! (ADR 0021). Its window exists only while it is open.

mod agenda;
mod notices;
mod page;
mod view;

use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use platform::apps::WindowId;
use platform::monitor::Monitor;
use platform::window::{Options, Window};
use store::Log;
use store::settings::Town;

use crate::product;
use agenda::Job;
pub(super) use agenda::ask_forecast;
use view::View;

/// A press on the clock takes the focus from the panel, which closes, and is heard only then:
/// this long before the press or later, it was the press that closed it.
const SAME_PRESS: Duration = Duration::from_millis(200);

/// A click on the clock.
#[derive(Debug, Clone)]
pub(crate) struct Click {
    pub(crate) monitor: Monitor,
    /// The panel's bottom right corner, on the screen, in pixels.
    pub(crate) corner: (i32, i32),
    /// When the button went down.
    pub(crate) pressed: Instant,
    /// The window that gets the focus back.
    pub(crate) previous: Option<WindowId>,
    pub(crate) town: Option<Town>,
}

/// What the dock does for the panel.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Wish {
    /// Opens Windows' own list of notifications.
    Notifications,
    /// Opens the program with this app user model id.
    Program(String),
    /// Opens a page in the browser.
    Page(&'static str),
    /// Keeps the town for the weather.
    Town(Option<Town>),
}

pub(super) struct DayPanel {
    window: Option<Window<View>>,
    /// When the last one began to close.
    left: Option<Instant>,
    /// To the thread that owns the calendars, once there is one.
    agenda: Option<Sender<Job>>,
    log: Rc<Log>,
}

impl DayPanel {
    pub(super) fn new(log: Rc<Log>) -> Self {
        Self {
            window: None,
            left: None,
            agenda: None,
            log,
        }
    }

    /// Opens the panel, or closes it when it is open or was as the button went down.
    pub(super) fn toggle(&mut self, click: Click) {
        let open = self
            .window
            .as_ref()
            .and_then(|window| window.with(|view, _| view.leave(true)));
        if open == Some(true)
            || self
                .left
                .take()
                .is_some_and(|left| left + SAME_PRESS >= click.pressed)
        {
            return;
        }
        self.window = None;
        let Some(agenda) = self.agenda() else {
            return;
        };
        let options = Options {
            class: product::DAY_CLASS,
            title: product::DAY_TITLE,
            topmost: true,
            tool: true,
            no_activate: false,
            composited: true,
            click_through: false,
        };
        let log = Rc::clone(&self.log);
        match Window::create(options, |window| View::new(window, click, agenda, log)) {
            Ok(window) => {
                window.with(View::start);
                self.window = Some(window);
            }
            Err(error) => self.log.error(format_args!("calendar: {error}")),
        }
    }

    fn agenda(&mut self) -> Option<Sender<Job>> {
        if self.agenda.is_none() {
            self.agenda = agenda::start()
                .inspect_err(|error| self.log.error(format_args!("calendar: {error}")))
                .ok();
        }
        self.agenda.clone()
    }

    /// Makes one frame if anything changed, and destroys the window once it has closed.
    /// Returns whether it drew, and what it wants done.
    pub(super) fn frame(&mut self) -> (bool, Vec<Wish>) {
        let Some((drew, wishes, left, closed)) = self.window.as_ref().and_then(|window| {
            window.with(|view, window| {
                let drew = view.frame(window);
                (drew, view.take_wishes(), view.left(), view.is_closed())
            })
        }) else {
            return (false, Vec::new());
        };
        self.left = left;
        if closed {
            self.window = None;
        }
        (drew, wishes)
    }
}
