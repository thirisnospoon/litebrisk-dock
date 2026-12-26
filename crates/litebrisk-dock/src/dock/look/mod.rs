//! A quick look at the file selected in Explorer (ADR 0030): a process of its own, started by
//! the dock when Space is pressed and gone when the window closes. Whatever is wrong with a file
//! or its decoder ends here and not in the dock.

mod content;
mod view;

use std::process::ExitCode;
use std::time::Duration;

use platform::event_loop::{self, Flow};
use platform::explorer;
use platform::monitor::Monitor;
use platform::process::SingleInstance;
use platform::shell::Apartment;
use platform::window::{Options, Window};

use crate::product;
use view::View;

/// The argument that makes this process the look.
pub(crate) const LOOK: &str = "--look";
const FRAME: Duration = Duration::from_millis(100);

pub(crate) fn run() -> ExitCode {
    let (_, log) = product::open("dock");
    match show() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log.warn(format_args!("quick look: {error}"));
            ExitCode::FAILURE
        }
    }
}

fn show() -> platform::Result<()> {
    // Space held down or pressed twice.
    let Some(_only) = SingleInstance::acquire(product::LOOK_LOCK)? else {
        return Ok(());
    };
    let _apartment = Apartment::enter()?;
    let Some(source) = explorer::list_in_front() else {
        return Ok(());
    };
    let middle = platform::apps::bounds(source).map(|bounds| bounds.center());
    let monitors = Monitor::all()?;
    let on = middle.and_then(|middle| monitors.iter().find(|one| one.bounds.contains(middle)));
    let Some(monitor) = on.or(monitors.first()).cloned() else {
        return Ok(());
    };
    let options = Options {
        class: product::LOOK_CLASS,
        title: product::LOOK_TITLE,
        topmost: true,
        tool: true,
        no_activate: true,
        composited: true,
        click_through: false,
    };
    let window = Window::create(options, |window| View::new(window, source, &monitor))?;
    window.with(|view, window| view.start(window));
    loop {
        let drew = window.with(|view, window| view.frame(window));
        let Some(drew) = drew.transpose()? else {
            return Ok(());
        };
        if window.with(|view, _| view.is_closed()).unwrap_or(true) {
            // Taking a large film apart takes seconds, and the process holds nothing else.
            window.as_ref().set_visible(false);
            std::process::exit(0);
        }
        let flow = if drew {
            event_loop::wait_for_frame(FRAME);
            event_loop::pump()
        } else {
            event_loop::wait()
        };
        if matches!(flow, Flow::Quit(_)) {
            return Ok(());
        }
    }
}
