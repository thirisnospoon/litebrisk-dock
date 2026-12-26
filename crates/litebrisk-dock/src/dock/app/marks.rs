//! Badges and progress programs put on their taskbar buttons, shown on the dock's icons
//! (ADR 0006).

use std::collections::HashMap;

use platform::apps::WindowId;
use platform::taskband::{Marks, Progress, ProgressState};
use platform::tray::TrayHost;
use platform::window::WindowRef;

use super::{Dock, Item};

impl Dock {
    pub(super) fn poll_marks(&mut self, window: WindowRef) {
        let host = self.notifications.host.as_ref();
        if let Some(marks) = host.and_then(TrayHost::take_marks) {
            self.adopt_marks(window, marks);
            self.untold.marks = true;
        }
    }

    /// Once the windows and the host are there, asks the windows open before for theirs.
    pub(super) fn ask_marks(&mut self) {
        if self.marks_asked || self.running.is_empty() {
            return;
        }
        if let Some(host) = &self.notifications.host {
            let windows: Vec<_> = self.running.iter().map(|running| running.window).collect();
            host.announce_buttons(&windows);
            self.marks_asked = true;
        }
    }

    pub(crate) fn marks(&self) -> &HashMap<WindowId, Marks> {
        &self.marks
    }

    pub(super) fn show_marks(&mut self) {
        let marks: Vec<Marks> = self.items.iter().map(|item| self.marks_of(item)).collect();
        if let Some(scene) = &mut self.scene {
            match scene.set_marks(&marks) {
                Ok(changed) => self.dirty |= changed,
                Err(error) => self.log.warn(format_args!("{error}")),
            }
        }
    }

    /// Of several windows, the first with a badge and the first with progress.
    pub(super) fn marks_of(&self, item: &Item) -> Marks {
        let of_windows = || {
            let windows = item.windows.iter().chain(&item.elsewhere);
            windows.filter_map(|window| self.marks.get(window))
        };
        let badged = of_windows().find(|marks| marks.badge.is_some());
        Marks {
            progress: of_windows().find_map(|marks| marks.progress),
            badge: badged.and_then(|marks| marks.badge.clone()),
            count: badged.and_then(|marks| marks.count),
        }
    }
}

/// Progress in words, since its colour must not be all that tells.
pub(super) fn describe(progress: Progress) -> String {
    let percent = progress.percent;
    match progress.state {
        ProgressState::Running => format!("{percent}%"),
        ProgressState::Busy => "In progress".into(),
        ProgressState::Paused => format!("Paused at {percent}%"),
        ProgressState::Failed => format!("Stopped at {percent}%"),
    }
}
