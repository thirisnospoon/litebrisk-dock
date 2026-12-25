//! Softer menus of other programs (ADR 0024).

use platform::apps::WindowId;
use platform::menus::MenuWatch;
use platform::window::WindowRef;

use super::Dock;

impl Dock {
    /// Hears of menus while the setting is on and no program fills the screen. The main dock does
    /// it for all.
    pub(super) fn watch_menus(&mut self, window: WindowRef) {
        let wanted = self.settings.soft_menus && !self.covered && !self.is_side();
        if !wanted {
            self.menu_watch = None;
        } else if self.menu_watch.is_none() {
            self.menu_watch = MenuWatch::new(window)
                .inspect_err(|error| self.log.warn(format_args!("{error}")))
                .ok();
        }
    }

    pub(super) fn toggle_soft_menus(&mut self, window: WindowRef) {
        self.settings.soft_menus = !self.settings.soft_menus;
        self.save_settings();
        self.watch_menus(window);
        self.show_panel();
    }

    /// The menus opened since the last call; `None` while menus are left alone.
    pub(crate) fn take_menus(&self) -> Option<Vec<WindowId>> {
        self.menu_watch.as_ref().map(MenuWatch::take)
    }
}
