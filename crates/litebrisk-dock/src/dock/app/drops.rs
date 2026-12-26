//! What another program drags over the dock (ADR 0017): files dropped on an icon open with its
//! app, and resting on an icon brings the app's window forward, to drop there.

use std::time::Duration;

use platform::PointPx;
use platform::apps::{self, WindowId};
use platform::drop_files::{Dragged, FileDrops};
use platform::input;
use platform::window::WindowRef;

use super::{Dock, Item, Kind};
use crate::dock::worker::{Job, Opener};

/// Before the id of an app in the names of the shell's list of programs.
pub(crate) const APPS_FOLDER: &str = r"shell:AppsFolder\";

pub(super) const HOLD_TIMER: usize = 16;
/// How long a drag rests on an icon or a picture of a window before that window comes forward.
const HOLD: Duration = Duration::from_millis(600);
/// Longer for a program that has to start, which cannot be taken back.
const HOLD_TO_START: Duration = Duration::from_millis(1000);

/// What a drag rests on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Held {
    /// An item, by its name.
    Item(String),
    /// A window, by its picture.
    Window(WindowId),
}

/// What resting on an app does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rest<W> {
    Start,
    Raise(W),
    /// Its windows show, to rest on one of them.
    Choose,
}

impl<W: Copy> Rest<W> {
    fn on(windows: &[W]) -> Self {
        match windows {
            [] => Self::Start,
            [window] => Self::Raise(*window),
            _ => Self::Choose,
        }
    }
}

impl Dock {
    pub(super) fn accept_files(&mut self, window: WindowRef) {
        match FileDrops::new(window) {
            Ok(drops) => self.drops = Some(drops),
            Err(error) => self.log.warn(format_args!("{error}")),
        }
    }

    pub(super) fn files_dragged(&mut self, window: WindowRef) {
        let dragged = self.drops.as_ref().map(FileDrops::take).unwrap_or_default();
        for step in dragged {
            match step {
                Dragged::Over(point) => self.files_over(window, point),
                Dragged::Left => self.files_left(window),
                Dragged::Dropped(files) => {
                    let app = self
                        .tip
                        .over
                        .and_then(|index| opener(self.items.get(index)?));
                    self.files_left(window);
                    if let Some(app) = app {
                        self.submit(Job::OpenWith { app, files });
                    }
                }
            }
        }
    }

    /// The row grows under them as under the pointer, which Windows does not report meanwhile.
    fn files_over(&mut self, window: WindowRef, point: PointPx) {
        self.close_menu(window, false);
        let picture = self.drag_on_previews(window, point);
        let over = self.item_at(point).filter(|_| picture.is_none());
        let app = over
            .and_then(|index| self.items.get(index))
            .filter(|item| matches!(item.kind, Kind::Pin(_) | Kind::Running));
        let held = match picture {
            Some(shot) => shot.map(Held::Window),
            None => app.map(|item| Held::Item(item.name.clone())),
        };
        self.hold(window, held);
        let welcome = over
            .and_then(|index| self.items.get(index))
            .is_some_and(|item| opener(item).is_some());
        if let Some(drops) = &self.drops {
            drops.set_welcome(welcome);
        }
        if self.magnification {
            if !self.expanded {
                self.set_expanded(window, true);
            }
            self.pointer = Some(self.geometry.to_dock(point.x));
            self.hover.set_target(1.0);
            self.dirty = true;
        }
        self.tip.over = over;
        self.update_tip(window);
    }

    /// Starts to wait when the drag comes to something else.
    fn hold(&mut self, window: WindowRef, held: Option<Held>) {
        if self.held == held {
            return;
        }
        let starts = |name: &String| {
            let mut items = self.items.iter();
            items.any(|item| &item.name == name && !item.running())
        };
        match &held {
            Some(Held::Item(name)) if starts(name) => window.set_timer(HOLD_TIMER, HOLD_TO_START),
            Some(_) => window.set_timer(HOLD_TIMER, HOLD),
            None => window.kill_timer(HOLD_TIMER),
        }
        self.held = held;
    }

    /// The drag has rested long enough. What it rests on is kept, so this happens once.
    pub(super) fn hold_due(&mut self, window: WindowRef) {
        window.kill_timer(HOLD_TIMER);
        match self.held.clone() {
            Some(Held::Item(name)) => {
                let Some(item) = self.items.iter().find(|item| item.name == name) else {
                    return;
                };
                let mut here = item.windows.clone();
                here.retain(|&window| apps::is_here(window));
                match Rest::on(&here) {
                    Rest::Start => {
                        // Lets the program come to the front, which the drag's source is at.
                        input::send_no_key();
                        self.launch(window, name);
                    }
                    Rest::Raise(target) => self.raise(target),
                    Rest::Choose => self.open_previews(window, &name),
                }
            }
            Some(Held::Window(target)) => {
                self.raise(target);
                self.close_previews(window);
            }
            None => {}
        }
    }

    /// Brings a window forward in the middle of a drag. A minimized one comes back at once: the
    /// right to do so passes to the drag's source with the next move of the mouse, before an
    /// animation would end.
    fn raise(&self, target: WindowId) {
        input::send_no_key();
        apps::activate(target);
        if apps::foreground() != Some(target) {
            self.log
                .warn(format_args!("a window did not come forward for a drag"));
        }
    }

    fn files_left(&mut self, window: WindowRef) {
        self.hold(window, None);
        self.drag_left_previews(window);
        self.pointer = None;
        self.hover.set_target(0.0);
        self.tip.over = None;
        self.update_tip(window);
        self.dirty = true;
    }
}

/// What opens files dropped on an item. Explorer is left out: it would show them, not open
/// them.
pub(super) fn opener(item: &Item) -> Option<Opener> {
    if !matches!(item.kind, Kind::Pin(_) | Kind::Running) {
        return None;
    }
    if let Some(id) = item.name.strip_prefix(APPS_FOLDER)
        && id.contains('!')
    {
        return Some(Opener::StoreApp(id.to_owned()));
    }
    let exe = item.key.exe()?;
    (exe.ends_with(".exe") && !exe.ends_with(r"\explorer.exe") && !exe.contains(r"\windowsapps\"))
        .then(|| Opener::Program(exe.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resting_on_an_app_starts_it_raises_its_window_or_lets_one_be_chosen() {
        assert_eq!(Rest::<u8>::on(&[]), Rest::Start);
        assert_eq!(Rest::on(&[1]), Rest::Raise(1));
        assert_eq!(Rest::on(&[1, 2]), Rest::Choose);
    }
}
