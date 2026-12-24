//! The dock process: one window and the loop that drives it (ADR 0001).

mod app;
mod draw;
mod file_labels;
mod flyout;
mod geometry;
mod launchpad;
mod layouts;
mod menu;
mod options;
mod panel;
mod previews;
mod scene;
mod settings;
mod sides;
mod status;
mod style;
mod switcher;
mod worker;

use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use platform::event_loop::{self, Flow};
use platform::window::{Options, Window};

use crate::product;
use app::{Dock, Spot};
use domain::switching::Command;
use launchpad::Launchpad;
pub(crate) use launchpad::{ICONS, run_icons};
use layouts::LayoutPanel;
use sides::Sides;
use switcher::Switcher;

/// The longest wait for a compositor tick; it normally returns within one refresh.
const FRAME_LIMIT: Duration = Duration::from_millis(100);

/// Runs the dock. `beside` when another one runs and is to be replaced (ADR 0014).
pub(crate) fn run(beside: bool) -> ExitCode {
    platform::process::name_this_thread("ui");
    let (data, log) = product::open("dock");
    let log = Rc::new(log);
    let mut launchpad = Launchpad::new(Rc::clone(&log));
    let mut switcher = Switcher::new(Rc::clone(&log));
    let mut layouts = LayoutPanel::new(Rc::clone(&log));
    let mut sides = Sides::new(Rc::clone(&log));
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
    window.with(|dock, window| dock.start(window, beside));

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
        drew |= sides.run(&window);
        drew |= run_launchpad(&window, &sides, &mut launchpad);
        drew |= run_switcher(&window, &mut switcher);
        drew |= run_layouts(&window, &mut layouts);
        window.with(Dock::arrive_when_ready);
        if drew {
            event_loop::wait_for_frame(FRAME_LIMIT);
        }
    };
    drop(layouts);
    drop(switcher);
    drop(launchpad);
    drop(sides);
    drop(window);
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// Opens or closes the launchpad when its item was clicked, and makes its frame. Returns
/// whether it drew.
fn run_launchpad(window: &Window<Dock>, sides: &Sides, launchpad: &mut Launchpad) -> bool {
    let spot: Option<Spot> = window
        .with(|dock, _| dock.take_launchpad_click())
        .flatten()
        .or_else(|| sides.take_launchpad_click());
    if let Some(spot) = spot
        && !launchpad.close()
        && let Some(opening) = window.with(|dock, _| dock.opening(spot))
    {
        launchpad.open(window.as_ref(), opening);
    }
    if !launchpad.is_open() {
        return false;
    }
    let (drew, requests) = launchpad.frame();
    let open = launchpad.is_open();
    window.with(|dock, window| dock.serve_launchpad(window, open, requests));
    sides.note_launchpad(open);
    drew
}

/// Turns to other keyboard layouts and makes the frame of their panel. Returns whether it drew.
fn run_layouts(window: &Window<Dock>, layouts: &mut LayoutPanel) -> bool {
    let turns = window.with(|dock, _| dock.take_layout_turns());
    for forward in turns.unwrap_or_default() {
        if let Some(choice) = window.with(|dock, _| dock.layout_choice()).flatten()
            && let Some(layout) = layouts.turn(choice, forward)
        {
            window.with(|dock, window| dock.use_layout(window, layout));
        }
    }
    layouts.frame()
}

/// Passes Alt+Tab on to the switcher and makes its frame. Returns whether it drew.
fn run_switcher(window: &Window<Dock>, switcher: &mut Switcher) -> bool {
    let (commands, due, takes_keys) = window
        .with(|dock, window| {
            let commands = dock.take_key_commands(window);
            (commands, dock.take_switch_due(), dock.takes_alt_tab())
        })
        .unwrap_or_default();
    for command in commands {
        match command {
            Command::Next | Command::Previous if !switcher.is_choosing() => {
                if let Some(opening) = window.with(Dock::begin_switch).flatten() {
                    switcher.begin(opening, command == Command::Next);
                }
            }
            command => switcher.command(command),
        }
    }
    if !takes_keys {
        switcher.cancel();
    }
    if due {
        switcher.show();
    }
    let (drew, clicked) = switcher.frame();
    if clicked {
        window.with(|dock, _| dock.end_switch());
    }
    drew
}
