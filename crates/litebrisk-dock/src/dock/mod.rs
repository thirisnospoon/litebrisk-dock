//! The dock process: one window and the loop that drives it (ADR 0001).

mod app;
mod arrivals;
mod banners;
mod day;
mod draw;
mod file_labels;
mod flyout;
mod genie;
mod geometry;
mod launchpad;
mod layouts;
mod level_panel;
mod look;
mod menu;
mod menus;
mod options;
mod panel;
mod previews;
mod scene;
mod settings;
mod sides;
mod status;
mod style;
mod switcher;
mod turning;
mod unfold;
mod wallpaper;
mod worker;

use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use platform::event_loop::{self, Flow};
use platform::window::{Options, Window};

use crate::product;
use app::{Dock, Spot};
use arrivals::Arrivals;
use banners::Banners;
use day::DayPanel;
use domain::switching::Command;
use genie::Genie;
use launchpad::Launchpad;
pub(crate) use launchpad::{ICONS, run_icons};
use layouts::LayoutPanel;
use level_panel::LevelPanel;
pub(crate) use look::{LOOK, run as run_look};
use menus::SystemMenus;
use sides::Sides;
use switcher::Switcher;
pub(crate) use wallpaper::{WALLPAPER, run as run_wallpaper};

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
    let mut levels = LevelPanel::new(Rc::clone(&log));
    let mut day = DayPanel::new(Rc::clone(&log));
    let mut genie = Genie::new(Rc::clone(&log));
    let mut menus = SystemMenus::new(Rc::clone(&log));
    let mut arrivals = Arrivals::new(Rc::clone(&log));
    let mut banners = Banners::new(Rc::clone(&log));
    let mut sides = Sides::new(Rc::clone(&log));
    let options = Options {
        class: product::DOCK_CLASS,
        title: product::TITLE,
        topmost: true,
        tool: true,
        no_activate: true,
        composited: true,
        click_through: false,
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
        drew |= run_levels(&window, &mut levels);
        drew |= run_day(&window, &mut day);
        drew |= run_genie(&window, &sides, &mut genie);
        drew |= run_arrivals(&window, &mut arrivals);
        let cards = window.with(|dock, _| dock.wants_notice_cards());
        drew |= banners.frame(cards == Some(true), &window.as_ref().waker());
        drew |= menus.frame(window.with(|dock, _| dock.take_menus()).flatten());
        window.with(Dock::arrive_when_ready);
        if drew {
            event_loop::wait_for_frame(FRAME_LIMIT);
        }
    };
    drop(menus);
    drop(banners);
    drop(arrivals);
    drop(genie);
    drop(day);
    drop(levels);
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
    if let Some(monitor) = window.with(|dock, _| dock.take_backdrop_due()).flatten() {
        launchpad.prepare(monitor);
    }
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

/// Opens or closes the calendar when the clock was clicked, and makes its frame. Returns
/// whether it drew.
fn run_day(window: &Window<Dock>, day: &mut DayPanel) -> bool {
    if let Some(click) = window.with(|dock, _| dock.take_clock_click()).flatten() {
        day.toggle(click);
    }
    let (drew, wishes) = day.frame();
    for wish in wishes {
        window.with(|dock, window| dock.grant(window, wish));
    }
    drew
}

/// Moves windows into their icons and out of them, on the monitor they are on. Returns
/// whether it drew.
fn run_genie(window: &Window<Dock>, sides: &Sides, genie: &mut Genie) -> bool {
    let docks = || std::iter::once(window).chain(sides.docks());
    let motions: Vec<_> = docks()
        .filter_map(|dock| dock.with(|dock, _| dock.take_motions()))
        .flatten()
        .collect();
    if let Some(turned) = window.with(|dock, _| dock.take_turned()).flatten() {
        genie.turn(turned, window.as_ref());
    }
    for (on, turned) in sides.docks().filter_map(|dock| {
        dock.with(|dock, on| Some((on, dock.take_turned()?)))
            .flatten()
    }) {
        genie.turn(turned, on);
    }
    let Some(style) = window.with(|dock, _| dock.minimize_style()).flatten() else {
        return genie.frame();
    };
    for (on, opened) in docks().filter_map(|dock| dock.with(|dock, on| (on, dock.take_opened()))) {
        for (concealed, icon) in opened {
            genie.open(concealed, style, icon, on);
        }
    }
    for motion in motions {
        let at = genie.place_of(motion).map(|place| place.center());
        let found = docks().find_map(|dock| {
            dock.with(|dock, on| {
                let here = at.is_some_and(|at| dock.is_on_monitor_of(at));
                Some((dock.icon_place(motion.window()).filter(|_| here)?, on))
            })
            .flatten()
        });
        let (icon, on) = found.map_or((None, window.as_ref()), |(icon, on)| (Some(icon), on));
        genie.start(motion, style, icon, on);
    }
    genie.frame()
}

/// Looks up devices that connected and makes the frame of their card. Returns whether it drew.
fn run_arrivals(window: &Window<Dock>, arrivals: &mut Arrivals) -> bool {
    let (heard, monitor) = window
        .with(|dock, _| (dock.take_connections(), dock.card_monitor()))
        .unwrap_or_default();
    if !heard.is_empty() {
        arrivals.hear(heard, &window.as_ref().waker());
    }
    arrivals.frame(monitor)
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

/// Shows the level a key has set and makes the frame of its panel. Returns whether it drew.
fn run_levels(window: &Window<Dock>, panel: &mut LevelPanel) -> bool {
    if let Some((shown, monitor, bottom)) = window.with(|dock, _| dock.take_level_shown()).flatten()
    {
        panel.show(shown, monitor, bottom);
    }
    panel.frame()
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
    if let Some(chosen) = switcher.take_chosen() {
        window.with(|dock, _| dock.turn_to(chosen));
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
