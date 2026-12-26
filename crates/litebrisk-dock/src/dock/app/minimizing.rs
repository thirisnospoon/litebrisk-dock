//! Minimizing windows into their icons (ADR 0022).

use domain::genie::Style;
use platform::apps::{self, WindowId};
use platform::captions::CaptionWatch;
use platform::minimizing::MinimizeWatch;
use platform::window::WindowRef;
use platform::{PointPx, RectPx};
use store::settings::MinimizeAnimation;

use super::Dock;
use crate::dock::genie::Motion;
use crate::dock::turning::bring_forward;

impl Dock {
    /// Begins or ceases to animate windows itself, as the settings say. The main dock does it
    /// for all.
    pub(super) fn watch_minimizing(&mut self, window: WindowRef) {
        let Some(animation) = &self.animation else {
            return;
        };
        if self.minimize_style().is_none() {
            self.captions = None;
            if self.minimizing.take().is_some() {
                animation.restore(&self.log);
            }
        } else if self.minimizing.is_none() && animation.turn_off(&self.log) {
            self.minimizing = MinimizeWatch::new(window)
                .inspect_err(|error| self.log.warn(format_args!("{error}")))
                .ok();
            if self.minimizing.is_none() {
                animation.restore(&self.log);
            } else if animation.was_on() {
                // Without it windows are maximized at once.
                self.captions = CaptionWatch::new()
                    .inspect_err(|error| self.log.warn(format_args!("{error}")))
                    .ok();
            }
        }
    }

    /// How windows go into their icons; `None` when they do not.
    pub(crate) fn minimize_style(&self) -> Option<Style> {
        match self.settings.minimize_animation {
            MinimizeAnimation::Genie => Some(Style::Pour),
            MinimizeAnimation::Shrink => Some(Style::Shrink),
            MinimizeAnimation::Off => None,
        }
    }

    pub(super) fn choose_minimize(&mut self, window: WindowRef, choice: usize) {
        let Some(&animation) = MinimizeAnimation::ALL.get(choice) else {
            return;
        };
        self.settings.minimize_animation = animation;
        self.save_settings();
        self.watch_minimizing(window);
        self.show_panel();
    }

    pub(super) fn note_minimized(&mut self) {
        if let Some(watch) = &self.minimizing {
            for one in watch.take() {
                let motion = if self.shown_desktop.take_leaving(one.window) {
                    Motion::PutAway
                } else {
                    Motion::Minimized
                };
                self.motions.push(motion(one.window, one.from));
            }
        }
    }

    pub(super) fn minimize(&mut self, window: WindowId) {
        if self.minimize_style().is_some() {
            self.motions.push(Motion::Minimize(window));
        } else {
            apps::minimize(window);
        }
    }

    /// Brings a window to the front, out of its icon when it is minimized.
    pub(super) fn bring(&mut self, window: WindowId) {
        if self.minimize_style().is_some() && apps::is_minimized(window) {
            self.motions.push(Motion::Restore(window));
        } else if self.turns_softly(window) {
            self.turned = Some(window);
        } else {
            apps::activate(window);
        }
    }

    /// Brings the window chosen with a short Alt+Tab to the front. A minimized one simply
    /// appears, as from the switcher's pictures.
    pub(crate) fn turn_to(&mut self, window: WindowId) {
        if self.turns_softly(window) {
            self.turned = Some(window);
        } else {
            bring_forward(window);
        }
    }

    fn turns_softly(&self, window: WindowId) -> bool {
        self.settings.switch_animation && !apps::is_minimized(window)
    }

    pub(crate) fn take_turned(&mut self) -> Option<WindowId> {
        self.turned.take()
    }

    pub(super) fn toggle_switch_animation(&mut self) {
        self.settings.switch_animation = !self.settings.switch_animation;
        self.save_settings();
        self.show_panel();
    }

    pub(crate) fn take_motions(&mut self) -> Vec<Motion> {
        std::mem::take(&mut self.motions)
    }

    pub(crate) fn is_on_monitor_of(&self, point: PointPx) -> bool {
        self.geometry.monitor.contains(point)
    }

    /// Where the icon of `window`'s app is on the screen; `None` when there is none to see.
    pub(crate) fn icon_place(&self, window: WindowId) -> Option<RectPx> {
        let index = self
            .items
            .iter()
            .position(|item| item.windows.contains(&window))?;
        self.item_place(index)
    }

    /// Where the icon of an item is on the screen; `None` while the dock is hidden.
    pub(super) fn item_place(&self, index: usize) -> Option<RectPx> {
        if self.covered {
            return None;
        }
        let slot = self.layout.slots.get(index)?;
        let geometry = &self.geometry;
        let half = slot.size * geometry.scale / 2.0;
        let middle = geometry.window.left as f32 + geometry.to_client(slot.center);
        let bottom = geometry.window.top as f32 + geometry.baseline;
        Some(RectPx {
            left: (middle - half) as i32,
            top: (bottom - 2.0 * half) as i32,
            right: (middle + half) as i32,
            bottom: bottom as i32,
        })
    }
}
