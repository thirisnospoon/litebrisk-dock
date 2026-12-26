//! How busy the PC is, next to the clock (ADR 0029).

use std::time::Duration;

use domain::load::Share;
use platform::load::Load;
use platform::window::WindowRef;

use super::Dock;
use crate::dock::menu::{self, Reading, Row};
use crate::dock::panel::Part;
use crate::dock::status::{self, LoadBars};
use crate::dock::worker::{Busy, Job, Program};

pub(super) const LOAD_TIMER: usize = 18;
pub(super) const BUSY_TIMER: usize = 19;
const EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, Default)]
pub(super) struct Loads {
    /// The setting is on.
    pub(super) shown: bool,
    now: Option<Load>,
    /// Read, and the answer has not come: a slow shell call is ahead of it.
    asked: bool,
    /// Clicked, and the programs are not known yet.
    opening: bool,
}

impl Loads {
    pub(super) fn bars(&self) -> Option<LoadBars> {
        self.shown.then(|| status::load_bars(self.now.as_ref()))
    }

    pub(super) fn describe(&self) -> Vec<String> {
        self.now
            .as_ref()
            .map_or_else(Vec::new, status::describe_load)
    }
}

impl Dock {
    /// Looks at the load every two seconds while it can be seen.
    pub(super) fn watch_load(&mut self, window: WindowRef) {
        let on = self.settings.load_icon && !self.is_side();
        self.notifications.load.shown = on;
        if on && !self.covered {
            self.load_due();
            window.set_timer(LOAD_TIMER, EVERY);
        } else {
            window.kill_timer(LOAD_TIMER);
        }
    }

    pub(super) fn load_due(&mut self) {
        let load = &mut self.notifications.load;
        if let Some(worker) = &self.worker
            && !std::mem::replace(&mut load.asked, true)
        {
            worker.submit(Job::Load);
        }
    }

    pub(super) fn load_answered(
        &mut self,
        window: WindowRef,
        result: platform::Result<Option<Load>>,
    ) {
        self.notifications.load.asked = false;
        let before = self.notifications.load.bars();
        match result {
            // The first look has nothing to compare with.
            Ok(None) => return,
            Ok(load) => self.notifications.load.now = load,
            Err(error) => {
                self.log.warn(format_args!("{error}"));
                self.notifications.load.now = None;
            }
        }
        if self.notifications.load.bars() != before {
            self.show_panel();
        }
        if self.is_over(Part::Load) {
            self.refresh_tip(window);
        }
    }

    /// The first look at the programs, before the click that asks about them.
    pub(super) fn expect_load_menu(&self) {
        if self.is_over(Part::Load)
            && let Some(worker) = &self.worker
        {
            worker.submit(Job::Busy { again: false });
        }
    }

    /// Finds what keeps the PC busy; the menu opens with the answer.
    pub(super) fn ask_busy(&mut self) {
        if let Some(worker) = &self.worker
            && !std::mem::replace(&mut self.notifications.load.opening, true)
        {
            worker.submit(Job::Busy { again: true });
        }
    }

    pub(super) fn ask_busy_again(&mut self, window: WindowRef) {
        window.kill_timer(BUSY_TIMER);
        if std::mem::take(&mut self.notifications.load.opening) {
            self.ask_busy();
        }
    }

    pub(super) fn busy_answered(&mut self, window: WindowRef, result: platform::Result<Busy>) {
        if !self.notifications.load.opening {
            return;
        }
        let busy = match result {
            Ok(Busy::Wait) => {
                window.set_timer(BUSY_TIMER, platform::load::APART);
                return;
            }
            Ok(busy) => busy,
            Err(error) => {
                self.log.warn(format_args!("{error}"));
                Busy::Wait
            }
        };
        self.notifications.load.opening = false;
        window.kill_timer(BUSY_TIMER);
        if self.menu_is_open() || self.is_carrying() || self.covered {
            return;
        }
        let now = self.notifications.load.now.as_ref();
        let mut rows = now.map_or_else(Vec::new, load_rows);
        if let Busy::Programs { busiest, largest } = busy {
            let cpu = |one: &Share<Program>| percent(one.cpu);
            let memory = |one: &Share<Program>| status::size(one.memory);
            rows.extend(program_rows("Using the processor", busiest, cpu));
            rows.extend(program_rows("Using memory", largest, memory));
        }
        if let Some(system) = platform::system::system_folder() {
            rows.push(Row {
                separated: !rows.is_empty(),
                ..menu::task_manager(&system)
            });
        }
        self.open_part_menu(window, Part::Load, rows);
    }

    pub(super) fn toggle_load_icon(&mut self, window: WindowRef) {
        self.settings.load_icon = !self.settings.load_icon;
        self.save_settings();
        self.watch_load(window);
        self.relayout(window);
    }
}

/// The PC as a whole.
fn load_rows(load: &Load) -> Vec<Row> {
    let whole = |value, part: f32| Reading {
        value,
        percent: Some((part.clamp(0.0, 1.0) * 100.0).round() as u8),
        icon: None,
    };
    let (used, all) = (status::size(load.memory_used), status::size(load.memory));
    let memory = load.memory_used as f32 / load.memory.max(1) as f32;
    let network = Reading {
        value: format!(
            "↓ {}/s   ↑ {}/s",
            status::size(load.received),
            status::size(load.sent)
        ),
        percent: None,
        icon: None,
    };
    vec![
        Row::reading(whole(percent(load.cpu), load.cpu), "Processor"),
        Row::reading(whole(format!("{used} of {all}"), memory), "Memory"),
        Row::reading(network, "Network"),
    ]
}

/// The programs under a heading, each with its icon and what it uses.
fn program_rows(
    title: &str,
    programs: Vec<Share<Program>>,
    value: impl Fn(&Share<Program>) -> String,
) -> Vec<Row> {
    if programs.is_empty() {
        return Vec::new();
    }
    let heading = Row {
        separated: true,
        ..Row::note(title)
    };
    let rows = programs.into_iter().map(|one| {
        let reading = Reading {
            value: value(&one),
            percent: None,
            icon: one.program.icon,
        };
        Row::reading(reading, &one.program.name)
    });
    std::iter::once(heading).chain(rows).collect()
}

fn percent(part: f32) -> String {
    format!("{:.0}%", part * 100.0)
}
