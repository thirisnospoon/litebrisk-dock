//! Docks on the other monitors (ADR 0018). Each is a whole dock of the same programs, without
//! what there is one of: the notification area, the taskbar, the keys, the updates and the
//! settings file. Those are the main dock's.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use domain::apps::AppKey;
use platform::apps::WindowId;
use platform::monitor::Monitor;
use platform::taskband::Marks;
use platform::window::WindowRef;
use store::{Log, Settings};

use super::{Dock, Kind};

/// What the docks have in common.
#[derive(Debug, Clone)]
pub(crate) struct Common {
    settings: Settings,
    /// What names the app of each pin, in the order of the pins.
    pin_keys: Vec<AppKey>,
}

/// What happened in one dock that the others have to know.
#[derive(Debug, Default)]
pub(crate) struct News {
    pub(crate) common: Option<Common>,
    pub(crate) marks: Option<HashMap<WindowId, Marks>>,
    /// The user wants to exit.
    pub(crate) exit: bool,
}

/// What of it has happened since it was last told.
#[derive(Debug, Default)]
pub(super) struct Untold {
    pub(super) common: bool,
    pub(super) marks: bool,
    pub(super) exit: bool,
}

impl Dock {
    /// A dock for another monitor.
    pub(crate) fn beside_main(
        window: WindowRef,
        monitor: Monitor,
        common: Common,
        log: Rc<Log>,
    ) -> platform::Result<Self> {
        let look = common.settings.look(&monitor.id);
        let id = monitor.id.clone();
        let mut dock = Self::on(window, monitor, look, common.settings, None, Some(id), log)?;
        dock.pin_keys = common.pin_keys;
        Ok(dock)
    }

    pub(super) fn is_side(&self) -> bool {
        self.side.is_some()
    }

    /// Shows a dock on another monitor.
    pub(crate) fn start_beside_main(&mut self, window: WindowRef) {
        let began = Instant::now();
        if self.pin_keys.iter().any(|key| !key.is_known()) {
            self.identify_pins();
        }
        self.request_windows();
        self.relayout(window);
        self.watch_bin(window);
        self.await_first_look(window, began + super::FIRST_LOOK);
        self.frame(window);
        self.start_covered();
        window.set_visible(!self.covered);
        if !self.join_shell(window) {
            self.wait_for_shell(window);
        }
        self.watch_windows(window);
        self.look_for_cover(window);
        self.accept_files(window);
        self.request_titles();
        self.log
            .info(format_args!("dock started on {}", self.monitor));
    }

    /// The monitors that should have a dock of their own, when that may have changed.
    pub(crate) fn take_side_monitors(&mut self) -> Option<Vec<Monitor>> {
        if self.changeover.is_arriving() || !std::mem::take(&mut self.sides_stale) {
            return None;
        }
        if !self.settings.every_monitor {
            return Some(Vec::new());
        }
        match Monitor::all() {
            Ok(mut monitors) => {
                monitors.retain(|monitor| monitor.id != self.monitor);
                Some(monitors)
            }
            Err(error) => {
                self.log.error(format_args!("{error}"));
                None
            }
        }
    }

    pub(crate) fn common(&self) -> Common {
        Common {
            settings: self.settings.clone(),
            pin_keys: self.pin_keys.clone(),
        }
    }

    pub(crate) fn take_news(&mut self) -> News {
        let untold = std::mem::take(&mut self.untold);
        News {
            common: untold.common.then(|| self.common()),
            marks: untold.marks.then(|| self.marks.clone()),
            exit: untold.exit,
        }
    }

    /// Takes over what the user changed on another dock.
    pub(crate) fn adopt(&mut self, window: WindowRef, common: Common) {
        let Common { settings, pin_keys } = common;
        let bin = settings.recycle_bin != self.settings.recycle_bin;
        self.settings = settings;
        self.pin_keys = pin_keys;
        self.pin_generation += 1;
        if self.pin_keys.iter().any(|key| !key.is_known()) {
            self.identify_pins();
        }
        if bin {
            self.watch_bin(window);
        }
        if self.carry.is_none() {
            // They come back where the settings have them, not where they were here.
            self.items.retain(|item| item.kind != Kind::Running);
        }
        self.rearrange(window);
        self.relayout(window);
        if self.reserved != self.geometry.reserve {
            self.reserve_edge();
        }
        self.watch_minimizing(window);
        // On disk they are the main dock's.
        self.write_settings();
    }

    pub(crate) fn adopt_marks(&mut self, window: WindowRef, marks: HashMap<WindowId, Marks>) {
        self.marks = marks;
        self.show_marks();
        self.refresh_tip(window);
    }

    /// The launchpad opened or closed, on this monitor or another.
    pub(crate) fn note_launchpad(&mut self, window: WindowRef, open: bool) {
        if self.launchpad_open != open {
            self.launchpad_open = open;
            self.look_for_cover(window);
        }
    }

    pub(super) fn toggle_every_monitor(&mut self) {
        self.settings.every_monitor = !self.settings.every_monitor;
        self.sides_stale = true;
        self.save_settings();
        self.show_panel();
    }
}
