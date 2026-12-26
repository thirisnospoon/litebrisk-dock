//! The dock's settings, shown in place of the hidden icons. A slider changes the dock while it
//! is dragged; the icons are scaled meanwhile and the edge kept along the bottom of the screen
//! stays put. Letting go draws the icons at the new size, takes the edge at the new height and
//! saves the settings.

use std::borrow::Cow;
use std::time::{Duration, Instant};

use platform::PointPx;
use platform::window::WindowRef;
use store::Look;
use store::settings::{Landscape, MinimizeAnimation};

use super::Dock;
use super::area::View;
use crate::dock::options::{AUTOSTART_REFUSED, Control, Page, SliderDrag, Steps, WEATHER_NO_TOWN};
use crate::dock::worker::{Job, Worker};

/// How long the end of the session waits for Task Scheduler's answer.
const AUTOSTART_WAIT: Duration = Duration::from_secs(1);

/// What is known of the start at sign-in (ADR 0004). Task Scheduler holds the truth and is
/// asked on the shell thread.
#[derive(Debug, Default)]
pub(super) struct Autostart {
    /// `None` until the first answer, or when it could not be read.
    on: Option<bool>,
    /// The last change was refused.
    refused: bool,
    /// Questions not answered yet.
    asked: usize,
}

impl Dock {
    /// How the dock looks on its monitor now.
    pub(super) fn look(&self) -> Look {
        self.settings.look(&self.monitor)
    }

    /// Shows the hidden icons or the settings; the window is laid out again for the new size.
    pub(super) fn set_view(&mut self, window: WindowRef, view: View) {
        if self.notifications.view != view {
            self.notifications.view = view;
            self.notifications.opening.change();
            self.notifications.hover = None;
            if view == View::Settings {
                self.notifications.page = Page::default();
                self.autostart.refused = false;
                self.ask_autostart(None);
            }
            self.relayout(window);
        }
    }

    /// A setting's value in use, the one being dragged included.
    pub(super) fn option_value(&self, control: Control) -> u32 {
        let look = self.look();
        match control {
            Control::IconSize => look.icon_size,
            Control::MagnifiedSize => look.magnified_size,
            Control::BottomMargin => look.bottom_margin,
            Control::Magnification => u32::from(look.magnification),
            Control::BatteryPercent => u32::from(self.settings.battery_percent),
            Control::EveryMonitor => u32::from(self.settings.every_monitor),
            Control::RecycleBin => u32::from(self.settings.recycle_bin),
            Control::WindowsKey => u32::from(self.settings.windows_key),
            Control::AltTab => u32::from(self.settings.alt_tab),
            Control::DockKeys => u32::from(self.settings.dock_keys),
            Control::LayoutPanel => u32::from(self.settings.layout_panel),
            Control::Minimize => MinimizeAnimation::ALL
                .iter()
                .position(|&one| one == self.settings.minimize_animation)
                .map_or(0, |at| at as u32),
            Control::Autostart => u32::from(self.autostart.on == Some(true)),
            Control::CheckUpdates => u32::from(self.settings.check_updates),
            Control::IdleUpdates => u32::from(self.settings.idle_updates),
            Control::VolumePanel => u32::from(self.settings.volume_panel),
            Control::SwitchAnimation => u32::from(self.settings.switch_animation),
            Control::NoticeCards => u32::from(self.settings.notice_cards),
            Control::QuickLook => u32::from(self.settings.quick_look),
            Control::LoadIcon => u32::from(self.settings.load_icon),
            Control::WindowPlaces => u32::from(self.settings.window_places),
            Control::SoftMenus => u32::from(self.settings.soft_menus),
            Control::BluetoothCard => u32::from(self.settings.bluetooth_card),
            Control::LivingWallpaper => u32::from(self.settings.living_wallpaper),
            Control::Landscape => Landscape::ALL
                .iter()
                .position(|&one| one == self.settings.landscape)
                .map_or(0, |at| at as u32),
            Control::LandscapeWeather => u32::from(self.shows_weather()),
            Control::Back | Control::Group(_) => 0,
        }
    }

    /// Where a slider's knob is, from 0 to 1: under the pointer while it is dragged.
    pub(super) fn option_fraction(&self, control: Control) -> f32 {
        match (self.notifications.slider, control.steps()) {
            (Some(drag), _) if drag.control == control => drag.fraction,
            (_, Some(steps)) => steps.fraction(self.option_value(control)),
            (_, None) => 0.0,
        }
    }

    /// Whether a setting applies now: the magnified size only while magnification is on, the
    /// start at sign-in once it is known.
    pub(super) fn option_enabled(&self, control: Control) -> bool {
        match control {
            Control::MagnifiedSize => self.look().magnification,
            Control::Autostart => self.autostart.on.is_some(),
            Control::IdleUpdates => self.settings.check_updates,
            Control::Landscape => self.settings.living_wallpaper,
            Control::LandscapeWeather => {
                self.settings.living_wallpaper && self.settings.weather.is_some()
            }
            _ => true,
        }
    }

    pub(super) fn start_slider(
        &mut self,
        window: WindowRef,
        control: Control,
        steps: &Steps,
        point: PointPx,
    ) {
        window.capture();
        self.notifications.slider = Some(SliderDrag {
            control,
            from: self.option_value(control),
            value: self.option_value(control),
            fraction: steps.fraction(self.option_value(control)),
        });
        self.move_slider(window, point);
    }

    /// Moves the knob under the pointer and the dock with it.
    pub(super) fn move_slider(&mut self, window: WindowRef, point: PointPx) {
        let Some(mut drag) = self.notifications.slider else {
            return;
        };
        let Some(steps) = drag.control.steps() else {
            return;
        };
        drag.fraction = Steps::fraction_at(self.along_options(point));
        let value = steps.value_at(drag.fraction);
        let changed = value != drag.value;
        drag.value = value;
        self.notifications.slider = Some(drag);
        if changed {
            self.set_option(drag.control, value);
            self.relayout(window);
        } else {
            self.show_panel();
        }
    }

    /// Keeps the dragged value.
    pub(super) fn finish_slider(&mut self, window: WindowRef) {
        let Some(drag) = self.notifications.slider.take() else {
            return;
        };
        window.release_capture();
        if drag.value == drag.from {
            self.show_panel();
        } else {
            self.commit_options(window);
        }
    }

    /// Puts the setting back as it was before the drag.
    pub(super) fn cancel_slider(&mut self, window: WindowRef) {
        let Some(drag) = self.notifications.slider.take() else {
            return;
        };
        window.release_capture();
        self.set_option(drag.control, drag.from);
        self.relayout(window);
    }

    pub(super) fn toggle_magnification(&mut self, window: WindowRef) {
        let on = self.look().magnification;
        self.set_option(Control::Magnification, u32::from(!on));
        self.commit_options(window);
    }

    pub(super) fn toggle_battery_percent(&mut self, window: WindowRef) {
        self.settings.battery_percent = !self.settings.battery_percent;
        self.save_settings();
        self.relayout(window);
    }

    pub(super) fn toggle_windows_key(&mut self, window: WindowRef) {
        self.settings.windows_key = !self.settings.windows_key;
        self.save_settings();
        self.watch_keys(window);
        self.show_panel();
    }

    pub(super) fn toggle_autostart(&mut self) {
        if let Some(on) = self.autostart.on {
            self.ask_autostart(Some(!on));
        }
    }

    /// What the row of a setting says when that is not its name.
    pub(super) fn option_label(&self, control: Control) -> Option<Cow<'static, str>> {
        match control {
            Control::Autostart => self.autostart.refused.then_some(AUTOSTART_REFUSED.into()),
            Control::LivingWallpaper => self.wallpaper.label(),
            Control::LandscapeWeather => self
                .settings
                .weather
                .is_none()
                .then_some(WEATHER_NO_TOWN.into()),
            _ => None,
        }
    }

    /// Asks whether the dock starts at sign-in, after changing it when `turn` says so.
    pub(super) fn ask_autostart(&mut self, turn: Option<bool>) {
        if let Some(worker) = &self.worker {
            worker.submit(Job::Autostart { turn });
            self.autostart.asked += 1;
        }
    }

    pub(super) fn autostart_answered(
        &mut self,
        turn: Option<bool>,
        result: platform::Result<bool>,
    ) {
        self.autostart.asked = self.autostart.asked.saturating_sub(1);
        match result {
            Ok(on) => {
                self.autostart.on = Some(on);
                if let Some(wanted) = turn {
                    self.autostart.refused = on != wanted;
                }
            }
            Err(error) => {
                self.log.warn(format_args!("start at sign-in: {error}"));
                match turn {
                    Some(_) => self.autostart.refused = true,
                    None => self.autostart.on = None,
                }
            }
        }
        if self.notifications.view == View::Settings {
            self.show_panel();
        }
    }

    /// Whether a dock with this data folder starts in the user's next session. Waits a moment
    /// for the answer asked for when the end of the session was announced.
    pub(super) fn starts_next_session(&mut self, window: WindowRef) -> bool {
        if self.overridden {
            return false;
        }
        let deadline = Instant::now() + AUTOSTART_WAIT;
        while self.autostart.asked > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            let done = self
                .worker
                .as_ref()
                .and_then(|w| Worker::next_within(w, left));
            let Some(done) = done else {
                return false;
            };
            self.handle(window, done);
        }
        self.autostart.on == Some(true)
    }

    fn set_option(&mut self, control: Control, value: u32) {
        let monitor = self.monitor.clone();
        match control {
            Control::IconSize => self.settings.set_icon_size(&monitor, value),
            Control::Magnification => self.settings.set_magnification(&monitor, value != 0),
            Control::MagnifiedSize => self.settings.set_magnified_size(value),
            Control::BottomMargin => self.settings.set_bottom_margin(value),
            // The rest are switches, each with a function of its own.
            _ => {}
        }
    }

    /// Saves the settings and lays the dock out for them: icons at their size and the edge at
    /// the dock's height.
    fn commit_options(&mut self, window: WindowRef) {
        self.save_settings();
        self.relayout(window);
        self.reload_icons();
        if self.reserved != self.geometry.reserve {
            self.reserve_edge();
        }
    }

    /// A client point's distance from the settings view's left edge, in DIPs.
    pub(super) fn along_options(&self, point: PointPx) -> f32 {
        (point.x as f32 - self.overflow_rect().left) / self.geometry.scale
    }

    /// The landscape whose picture is at a client point.
    pub(super) fn landscape_at(&self, point: PointPx) -> usize {
        let from_top = (point.y as f32 - self.overflow_rect().top) / self.geometry.scale;
        let row = self.notifications.page.span(Control::Landscape);
        let y = from_top - row.map_or(0.0, |(top, _)| top);
        let count = Control::Landscape.choices().len();
        let pictures = self.notifications.page.pictures();
        pictures.at(self.along_options(point), y, count)
    }
}
