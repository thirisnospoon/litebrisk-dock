//! The dock process: one window and the loop that drives it (ADR 0001).

mod app;
mod draw;
mod flyout;
mod geometry;
mod launchpad;
mod menu;
mod options;
mod panel;
mod previews;
mod scene;
mod settings;
mod status;
mod style;
mod worker;

use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use platform::event_loop::{self, Flow};
use platform::window::{Options, Window};

use crate::product;
use app::Dock;
use launchpad::Launchpad;
pub(crate) use launchpad::{ICONS, run_icons};

/// The longest wait for a compositor tick; it normally returns within one refresh.
const FRAME_LIMIT: Duration = Duration::from_millis(100);

pub(crate) fn run() -> ExitCode {
    platform::process::name_this_thread("ui");
    let (data, log) = product::open("dock");
    let log = Rc::new(log);
    let mut launchpad = Launchpad::new(Rc::clone(&log));
    let options = Options {
        class: product::DOCK_CLASS,
        title: product::TITLE,
        topmost: true,
        tool: true,
        no_activate: true,
        composited: true,
    };
    let window = match Window::create(options, |window| Dock::new(window, data, log)) {
        Ok(window) => window,
        // Nothing to log to that the dock still owns; the supervisor logs the exit code.
        Err(_) => return ExitCode::FAILURE,
    };
    window.with(Dock::start);

    // Sleep in `wait` while nothing changes. After a frame, wait for the compositor's next tick
    // before looking again, so a burst of input makes one frame per refresh, and an animation
    // runs exactly at the display's rate.
    let mut drew = false;
    let code = loop {
        let flow = if drew {
            event_loop::pump()
        } else {
            event_loop::wait()
        };
        if let Flow::Quit(code) = flow {
            break code;
        }
        drew = window.with(Dock::frame).unwrap_or(false);
        drew |= run_launchpad(&window, &mut launchpad);
        if drew {
            event_loop::wait_for_frame(FRAME_LIMIT);
        }
    };
    drop(launchpad);
    drop(window);
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// Opens or closes the launchpad when its item was clicked, and makes its frame. Returns
/// whether it drew.
fn run_launchpad(window: &Window<Dock>, launchpad: &mut Launchpad) -> bool {
    if let Some(opening) = window.with(|dock, _| dock.take_launchpad_click()).flatten()
        && !launchpad.close()
    {
        launchpad.open(window.as_ref(), opening);
    }
    if !launchpad.is_open() {
        return false;
    }
    let (drew, requests) = launchpad.frame();
    let open = launchpad.is_open();
    window.with(|dock, _| dock.serve_launchpad(open, requests));
    drew
}
