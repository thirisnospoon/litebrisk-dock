//! The volume and brightness keys with a panel of the dock's own (ADR 0023).

use std::time::Duration;

use platform::brightness::BrightnessWatch;
use platform::flyout::{self, FlyoutWatch};
use platform::fullscreen;
use platform::monitor::Monitor;
use platform::volume_keys::VolumeKeys;
use platform::window::WindowRef;

use super::Dock;
use crate::dock::level_panel::Shown;

pub(super) const FLYOUT_TIMER: usize = 14;
/// How long after a change of the brightness Windows' panel is waited for, and how often it is
/// looked whether it has gone.
const FLYOUT_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
pub(super) struct Levels {
    keys: Option<VolumeKeys>,
    brightness_watch: Option<BrightnessWatch>,
    /// In percent, once told.
    brightness: Option<u8>,
    /// Alive from a change of the brightness until Windows' panel has gone.
    flyout: Option<FlyoutWatch>,
    /// What a key has set, for the panel.
    shown: Option<Shown>,
}

impl Dock {
    /// Takes the volume keys and follows the brightness while the setting is on. The main dock
    /// does it for all.
    pub(super) fn watch_levels(&mut self, window: WindowRef) {
        if !self.settings.volume_panel || self.is_side() {
            self.levels = Levels::default();
            return;
        }
        if self.levels.keys.is_none() {
            self.levels.keys = VolumeKeys::new(window)
                .inspect_err(|error| self.log.warn(format_args!("{error}")))
                .ok();
        }
        if self.levels.brightness_watch.is_none() {
            self.levels.brightness_watch = BrightnessWatch::new(window)
                .inspect_err(|error| self.log.warn(format_args!("{error}")))
                .ok();
        }
    }

    /// Before anything is hidden: one that crashed may have left Windows' panel hidden.
    pub(super) fn give_flyout_back(&self) {
        if flyout::give_back() {
            self.log
                .info(format_args!("Windows' brightness panel was given back"));
        }
    }

    pub(super) fn toggle_volume_panel(&mut self, window: WindowRef) {
        self.settings.volume_panel = !self.settings.volume_panel;
        self.save_settings();
        self.watch_levels(window);
        self.show_panel();
    }

    /// The brightness changed. Only when Windows shows its panel for it was it a key: light
    /// around the PC, a charger and a slider change it too.
    pub(super) fn brightness_changed(&mut self, window: WindowRef, percent: u8) {
        let before = self.levels.brightness.replace(percent);
        if before.is_none_or(|before| before == percent)
            || self.levels.brightness_watch.is_none()
            || fullscreen::is_exclusive()
        {
            return;
        }
        if self.levels.flyout.is_none() {
            self.levels.flyout = FlyoutWatch::new(window)
                .inspect_err(|error| self.log.warn(format_args!("{error}")))
                .ok();
        }
        window.set_timer(FLYOUT_TIMER, FLYOUT_WAIT);
        self.show_brightness();
    }

    /// Shows the brightness in place of Windows' panel, once that is hidden.
    pub(super) fn show_brightness(&mut self) {
        if self.levels.flyout.as_ref().is_some_and(FlyoutWatch::hides)
            && let Some(percent) = self.levels.brightness
        {
            self.show_key_level(Shown::Screen(percent));
        }
    }

    /// Lets go of Windows' panel once it has gone, or when it did not come.
    pub(super) fn flyout_due(&mut self, window: WindowRef) {
        if !self.levels.flyout.as_ref().is_some_and(FlyoutWatch::hides) {
            window.kill_timer(FLYOUT_TIMER);
            self.levels.flyout = None;
        }
    }

    pub(super) fn show_key_level(&mut self, shown: Shown) {
        if !fullscreen::is_exclusive() {
            self.levels.shown = Some(shown);
        }
    }

    /// The level to show on the panel, after a key changed it, and where: the monitor and the
    /// height the dock takes at its bottom.
    pub(crate) fn take_level_shown(&mut self) -> Option<(Shown, Monitor, i32)> {
        let shown = self.levels.shown.take()?;
        let (monitor, _) = self.place()?;
        // Under a full-screen program there is no dock to stay above.
        Some((shown, monitor, if self.covered { 0 } else { self.reserved }))
    }
}
