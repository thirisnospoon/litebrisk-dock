//! Files dragged from another program onto an icon open with its app (ADR 0017).

use platform::PointPx;
use platform::drop_files::{Dragged, FileDrops};
use platform::window::WindowRef;

use super::{Dock, Item, Kind};
use crate::dock::worker::{Job, Opener};

/// Before the id of an app in the names of the shell's list of programs.
pub(super) const APPS_FOLDER: &str = r"shell:AppsFolder\";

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
        self.close_previews(window);
        let over = self.item_at(point);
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

    fn files_left(&mut self, window: WindowRef) {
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
