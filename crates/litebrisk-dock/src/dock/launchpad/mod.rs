//! The launchpad: every installed program on the whole screen, in the user's own order with
//! folders, and a search (ADR 0007). It exists only while it is open; what stays behind is a
//! [`Library`], so the next opening shows the last known programs at once.

mod board;
mod corners;
mod drag;
mod folder;
mod gather;
mod grid;
mod icons;
mod library;
mod loader;
mod look;
mod menu;
mod pages;
mod parts;
pub(super) mod picture;
mod view;
mod wheel;
mod worker;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use domain::launchpad::Order;
use platform::apps::WindowId;
use platform::monitor::Monitor;
use platform::session::End;
use platform::shell::Pixels;
use platform::window::{Options, Window, WindowRef};
use store::Log;
use store::cache::Cache;

use crate::product;
pub(super) use gather::gather;
use library::Library;
pub(crate) use loader::{ICONS, run as run_icons};
use view::View;

/// What it needs from the dock to open.
pub(super) struct Opening {
    pub(super) monitor: Monitor,
    /// The strip along the bottom edge that the dock covers, in pixels.
    pub(super) bottom: i32,
    /// Where the order is kept; `None` without a data folder.
    pub(super) path: Option<PathBuf>,
    /// Where the programs and icons last seen are kept, likewise.
    pub(super) cache: Option<PathBuf>,
    /// The window that gets the focus back.
    pub(super) previous: Option<WindowId>,
    pub(super) clicked: Instant,
}

/// What the dock does for it, on a thread that outlives the window.
#[derive(Debug, PartialEq)]
pub(super) enum Request {
    /// Opens the program with this shell name.
    Launch(String),
    /// Shows a file in its folder.
    Reveal(String),
    End(End),
    Save(Order),
    SaveCache(Cache),
}

/// The launchpad's window while there is one, and what is kept between openings.
pub(super) struct Launchpad {
    window: Option<Window<View>>,
    library: Library,
    /// The backdrop made before the first opening.
    backdrop: Option<Receiver<Pixels>>,
    log: Rc<Log>,
}

impl Launchpad {
    pub(super) fn new(log: Rc<Log>) -> Self {
        Self {
            window: None,
            library: Library::default(),
            backdrop: None,
            log,
        }
    }

    /// Gets the backdrop for the monitor with this id ready.
    pub(super) fn prepare(&mut self, monitor: String) {
        self.backdrop = worker::prepare_backdrop(monitor)
            .inspect_err(|error| self.log.warn(format_args!("launchpad: {error}")))
            .ok();
    }

    /// Opens it, behind the dock's window `dock` so the dock stays in reach.
    pub(super) fn open(&mut self, dock: WindowRef, opening: Opening) {
        let options = Options {
            class: product::LAUNCHPAD_CLASS,
            title: product::LAUNCHPAD_TITLE,
            topmost: true,
            tool: true,
            no_activate: false,
            composited: true,
            click_through: false,
        };
        let mut library = std::mem::take(&mut self.library);
        if let Some(pixels) = self.backdrop.take().and_then(|ready| ready.try_recv().ok()) {
            library.backdrop.get_or_insert(pixels);
        }
        let log = Rc::clone(&self.log);
        match Window::create(options, |window| View::new(window, opening, library, log)) {
            Ok(window) => {
                window.with(|view, window| view.start(window, dock));
                self.window = Some(window);
            }
            // The library went with it and is read again next time.
            Err(error) => self.log.error(format_args!("launchpad: {error}")),
        }
    }

    /// Starts closing it. False when it is not open.
    pub(super) fn close(&self) -> bool {
        self.window.as_ref().is_some_and(|window| {
            window
                .with(|view, window| view.close(window, true))
                .is_some()
        })
    }

    pub(super) fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// Makes one frame if anything changed, and destroys the window once it has closed.
    /// Returns whether it drew, and what it wants done.
    pub(super) fn frame(&mut self) -> (bool, Vec<Request>) {
        let Some((drew, requests, closed)) = self.window.as_ref().and_then(|window| {
            window.with(|view, window| {
                let drew = view.frame(window);
                let closed = view.is_closed().then(|| {
                    view.pass_focus(window);
                    view.take_library()
                });
                (drew, view.take_requests(), closed)
            })
        }) else {
            return (false, Vec::new());
        };
        if let Some(library) = closed {
            self.library = library;
            self.window = None;
            platform::memory::give_back_freed();
        }
        (drew, requests)
    }
}
