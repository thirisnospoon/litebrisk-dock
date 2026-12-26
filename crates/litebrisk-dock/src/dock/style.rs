//! How the dock looks and moves. Lengths are in DIPs.

use std::time::Duration;

use domain::magnify::Metrics;
use platform::compose::Color;
use store::Look;

use super::status::Supply;

/// The icon size the proportions below were drawn for; other sizes scale them.
const REFERENCE_ICON: f32 = 48.0;
const GAP: f32 = 6.0;
const PADDING: f32 = 8.0;
/// Over how many neighbours the growth under the pointer fades.
const REACH: f32 = 2.6;

/// Icons never shrink below this to fit a narrow screen; the row is clipped instead.
const MIN_ICON: f32 = 24.0;

/// Space between the background's top and bottom edges and the icons at rest.
const VERTICAL_PADDING: f32 = 7.0;
/// Room above the tallest icon, so its top edge is not cut by the window.
pub(crate) const TOP_ROOM: f32 = 6.0;
/// Space kept free on each side of the screen.
pub(crate) const SIDE_MARGIN: f32 = 8.0;

const RADIUS: f32 = 18.0;

/// Space kept between the row of icons and the notification area.
pub(crate) const PANEL_GAP: f32 = 12.0;
/// The notification area is as tall as the dock's background up to this height. Its icons and
/// text keep their size, so past it the area gains only this share of what the background
/// gains.
const PANEL_FULL_HEIGHT: f32 = 62.0;
const PANEL_GROWTH: f32 = 0.35;
/// The notification area: the side room inside it, and the width of a slot holding a tray
/// icon or the quick settings button.
pub(crate) const PANEL_PADDING: f32 = 6.0;
pub(crate) const PANEL_SLOT: f32 = 30.0;
pub(crate) const ARROW_SLOT: f32 = 24.0;
/// The hidden icons: a grid above the arrow, `OVERFLOW_GAP` above the dock's background.
pub(crate) const OVERFLOW_COLUMNS: usize = 5;
pub(crate) const OVERFLOW_CELL: f32 = 36.0;
pub(crate) const OVERFLOW_PADDING: f32 = 8.0;
pub(crate) const OVERFLOW_GAP: f32 = 8.0;
pub(crate) const OVERFLOW_RADIUS: f32 = 12.0;
/// Wide enough for the hint shown while no icon is hidden.
pub(crate) const OVERFLOW_EMPTY_WIDTH: f32 = 190.0;
pub(crate) const OVERFLOW_HINT: &str = "Drag icons here to hide them";
/// The footer under the hidden icons that opens the dock's settings: its height, and the
/// least width that fits its label.
pub(crate) const OVERFLOW_FOOTER: f32 = 32.0;
pub(crate) const OVERFLOW_FOOTER_WIDTH: f32 = 150.0;
/// The app's icon in place of a window's picture that cannot be had.
pub(crate) const PREVIEW_ICON: f32 = 48.0;
/// The hairline around a window's picture, and the button that closes the window.
pub(crate) const PREVIEW_LINE: Color = Color::rgba(255, 255, 255, 0.14);
pub(crate) const PREVIEW_CLOSE: Color = Color::rgba(28, 28, 34, 0.88);
/// How far a panel rises as it opens.
pub(crate) const RISE: f32 = 12.0;
/// How far the pointer moves with a button down before an icon is dragged.
pub(crate) const DRAG_THRESHOLD: f32 = 4.0;
/// A dragged icon is shown this much larger, so it reads as lifted.
pub(crate) const DRAG_SCALE: f32 = 1.2;
/// The label above an icon that letting go removes.
pub(crate) const REMOVE_GLYPH: &str = "\u{E74D}";
pub(crate) const REMOVE_LABEL: &str = "Remove";
pub(crate) const BADGE_HEIGHT: f32 = 30.0;
pub(crate) const BADGE_PADDING: f32 = 12.0;
pub(crate) const BADGE_SPACE: f32 = 7.0;
/// The label over what the pointer is on: the room around its text and the most width the text
/// takes, and the room for it above everything else in the window, five lines tall.
pub(crate) const TIP_PADDING: (f32, f32) = (10.0, 6.0);
pub(crate) const TIP_WIDTH: f32 = 320.0;
pub(crate) const TIP_ROOM: f32 = 108.0;
/// How much an icon taken off the dock shrinks as it fades.
pub(crate) const LEAVE_SHRINK: f32 = 0.4;
pub(crate) const TRAY_ICON: f32 = 20.0;
/// Room on each side of the battery inside its slot: what a sign has in `PANEL_SLOT`, so
/// everything in the area is the same distance apart.
pub(crate) const STATUS_PADDING: f32 = (PANEL_SLOT - ICON_SIZE) / 2.0;
/// The room of the line before the recycle bin, in slots, and the line's height, in icons.
pub(crate) const DIVIDER_ROOM: f32 = 0.35;
pub(crate) const DIVIDER_HEIGHT: f32 = 0.8;
pub(crate) const DIVIDER_FILL: Color = Color::rgba(255, 255, 255, 0.22);
/// What a sign could show and does not, such as the waves of a louder sound.
pub(crate) const FAINT_COLOR: Color = Color::rgba(255, 255, 255, 0.28);
/// The battery's case and the cap at its right end, width and height; the room between the
/// case's line and the charge in it, and between the number and the case.
pub(crate) const BATTERY: (f32, f32) = (25.0, 13.0);
pub(crate) const BATTERY_CAP: (f32, f32) = (2.0, 5.0);
pub(crate) const BATTERY_RADIUS: f32 = 4.0;
pub(crate) const BATTERY_LINE: f32 = 1.0;
pub(crate) const BATTERY_INSET: f32 = 2.0;
pub(crate) const BATTERY_SPACE: f32 = 6.0;
pub(crate) const BATTERY_CASE: Color = Color::rgba(255, 255, 255, 0.5);
/// The sign over the charged part.
pub(crate) const BATTERY_INK: Color = Color::rgba(24, 24, 28, 0.95);
/// The two bars of the load, each of so many steps, and the room between them.
pub(crate) const LOAD_BAR: (f32, f32) = (5.0, 15.0);
pub(crate) const LOAD_GAP: f32 = 3.0;
pub(crate) const LOAD_STEPS: u8 = 15;
/// From this step on the PC has little left.
pub(crate) const LOAD_FULL: u8 = 13;
/// The height of a bar in the menu of the load.
pub(crate) const READING_BAR: f32 = 6.0;
/// Room on each side of the clock's text inside its slot.
pub(crate) const CLOCK_PADDING: f32 = 8.0;
pub(crate) const TEXT_FONT: &str = "Segoe UI Variable Text";
pub(crate) const TEXT_SIZE: f32 = 12.0;
pub(crate) const ICON_FONT: &str = "Segoe Fluent Icons";
pub(crate) const ICON_SIZE: f32 = 16.0;
/// Glyphs in Segoe Fluent Icons: sliders, for the quick settings button, and the chevrons of the arrow, up while the hidden icons
/// are closed.
pub(crate) const QUICK_SETTINGS_GLYPH: &str = "\u{E9E9}";
pub(crate) const ARROW_UP_GLYPH: &str = "\u{E70E}";
pub(crate) const ARROW_DOWN_GLYPH: &str = "\u{E70D}";
pub(crate) const ARROW_SIZE: f32 = 12.0;
/// The settings gear, and the chevron that leads back from the settings.
pub(crate) const GEAR_GLYPH: &str = "\u{E713}";
/// Marks the current choice in a menu.
pub(crate) const CHECK_GLYPH: &str = "\u{E73E}";
/// Closes a window from its preview.
pub(crate) const CLOSE_GLYPH: &str = "\u{E711}";
pub(crate) const BACK_GLYPH: &str = "\u{E76B}";
/// A slider's track and the part of it up to the value, its knob, and a switch.
pub(crate) const TRACK_FILL: Color = Color::rgba(255, 255, 255, 0.18);
pub(crate) const VALUE_FILL: Color = Color::rgba(255, 255, 255, 0.85);
pub(crate) const KNOB_FILL: Color = Color::rgba(255, 255, 255, 0.95);
pub(crate) const KNOB_ON_FILL: Color = Color::rgba(34, 34, 40, 0.95);
/// A button at rest in a menu, and the corners of buttons and highlights.
pub(crate) const BUTTON_FILL: Color = Color::rgba(255, 255, 255, 0.1);
pub(crate) const HIGHLIGHT_RADIUS: f32 = 6.0;
/// The small pictures of the landscapes, and the ring around the chosen one.
pub(crate) const PICTURE_RADIUS: f32 = 4.0;
pub(crate) const PICTURE_RING: f32 = 1.5;
pub(crate) const TRACK_HEIGHT: f32 = 4.0;
pub(crate) const THUMB: f32 = 14.0;
/// The opacity of a setting that does not apply now, such as the magnified size while
/// magnification is off.
pub(crate) const DISABLED_OPACITY: f32 = 0.4;
pub(crate) const TEXT_COLOR: Color = Color::rgba(255, 255, 255, 0.92);
/// The time and the keyboard layout's name; the day under the time is quieter.
pub(crate) const STRONG_SIZE: f32 = 13.0;
pub(crate) const STRONG_WEIGHT: u16 = 600;
pub(crate) const DAY_SIZE: f32 = 11.0;
/// A newer version is out.
pub(crate) const UPDATE_COLOR: Color = Color::rgba(96, 205, 255, 1.0);
pub(crate) const UPDATE_GLYPH: &str = "\u{E896}";
pub(crate) const DAY_COLOR: Color = Color::rgba(255, 255, 255, 0.6);
pub(crate) const HOVER_FILL: Color = Color::rgba(255, 255, 255, 0.10);
pub(crate) const PRESSED_FILL: Color = Color::rgba(255, 255, 255, 0.18);
/// Marks on an icon, as parts of its edge: the badge, and the bar that shows progress.
pub(crate) const APP_BADGE: f32 = 0.36;
/// A badge with a number, as parts of the icon at rest: its height, how far it goes over the
/// icon's edges, and the size of the digits.
pub(crate) const COUNT_HEIGHT: f32 = 0.41;
pub(crate) const COUNT_OUT: f32 = 0.07;
pub(crate) const COUNT_TEXT: f32 = 0.29;
pub(crate) const COUNT_COLOR: Color = Color::rgba(235, 62, 54, 1.0);
pub(crate) const MOST_COUNTED: u32 = 99;
pub(crate) const PROGRESS_WIDTH: f32 = 0.8;
pub(crate) const PROGRESS_HEIGHT: f32 = 0.1;
/// Where the bar ends, from the icon's top.
pub(crate) const PROGRESS_BOTTOM: f32 = 0.96;
pub(crate) const PROGRESS_TRACK: Color = Color::rgba(0, 0, 0, 0.6);
pub(crate) const PROGRESS_COLOR: Color = Color::rgba(96, 205, 255, 1.0);
pub(crate) const PROGRESS_BUSY_COLOR: Color = Color::rgba(96, 205, 255, 0.5);
pub(crate) const PROGRESS_FAILED_COLOR: Color = Color::rgba(255, 99, 97, 1.0);
/// How high an icon hops when its app wants attention, in icon sizes, and the bar that takes
/// the place of its dot, in dots wide.
pub(crate) const HOP: f32 = 0.35;
pub(crate) const ATTENTION_WIDTH: f32 = 3.5;
pub(crate) const ATTENTION_COLOR: Color = Color::rgba(255, 159, 64, 1.0);
/// How strong the dot is under an app that runs on another virtual desktop only.
pub(crate) const ELSEWHERE_OPACITY: f32 = 0.4;
/// The dot under a running app.
const DOT: f32 = 4.0;

/// How long magnification takes to come in and to go away.
pub(crate) const HOVER_SETTLE: Duration = Duration::from_millis(240);
/// How long icons take to make room for one carried along the row, and a dropped one to reach
/// its place.
pub(crate) const ROW_SETTLE: Duration = Duration::from_millis(220);
/// How long the notification area takes to widen or narrow when an icon comes or goes.
pub(crate) const PANEL_SETTLE: Duration = Duration::from_millis(160);
/// How long a panel or a menu takes to open and to close, and to turn into another size.
pub(crate) const OPEN_SETTLE: Duration = Duration::from_millis(420);
pub(crate) const CLOSE_SETTLE: Duration = Duration::from_millis(260);
pub(crate) const TURN_SETTLE: Duration = Duration::from_millis(380);
/// How long a label takes to come and go.
pub(crate) const LABEL_SETTLE: Duration = Duration::from_millis(220);
/// How long a switch in the settings takes to go over.
pub(crate) const SWITCH_SETTLE: Duration = Duration::from_millis(300);

/// The opacity of an icon while the button is held on it.
pub(crate) const PRESSED_OPACITY: f32 = 0.6;

/// The dock's background, top and bottom: the wallpaper shows through.
pub(crate) const FILL: (Color, Color) =
    (Color::rgba(58, 58, 64, 0.62), Color::rgba(34, 34, 40, 0.72));
/// The panel above the arrow: dense enough that its text reads over any window behind it.
pub(crate) const POPUP_FILL: (Color, Color) =
    (Color::rgba(46, 46, 52, 0.96), Color::rgba(34, 34, 40, 0.97));
pub(crate) const HIGHLIGHT: Color = Color::rgba(255, 255, 255, 0.20);
pub(crate) const OUTLINE: Color = Color::rgba(0, 0, 0, 0.35);
pub(crate) const DOT_COLOR: Color = Color::rgba(255, 255, 255, 0.85);

pub(crate) fn battery_fill(supply: Supply) -> Color {
    match supply {
        Supply::PluggedIn => Color::rgba(98, 211, 134, 1.0),
        Supply::Saving => Color::rgba(245, 200, 90, 1.0),
        Supply::Low => Color::rgba(255, 112, 102, 1.0),
        Supply::OnBattery => Color::rgba(255, 255, 255, 0.88),
    }
}

/// The sign in the case, a bolt or a leaf, with its font and size: the bolt of the icon
/// font is an outline, too thin at this size.
pub(crate) fn battery_glyph(supply: Supply) -> Option<(&'static str, f32, &'static str)> {
    match supply {
        Supply::PluggedIn => Some(("Segoe UI Symbol", 13.0, "\u{26A1}")),
        Supply::Saving => Some((ICON_FONT, 9.0, "\u{E8BE}")),
        Supply::Low | Supply::OnBattery => None,
    }
}

/// The dock's lengths for one icon size, in DIPs: spacing and corners grow with the icons, so
/// a larger dock keeps the same shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Proportions {
    pub(crate) metrics: Metrics,
    pub(crate) vertical_padding: f32,
    pub(crate) radius: f32,
    pub(crate) dot: f32,
    /// Space between the background and the bottom of the screen; it does not grow with
    /// the icons.
    pub(crate) bottom_margin: f32,
}

impl Proportions {
    /// The dock as `look` describes it; without magnification icons keep their size under
    /// the pointer.
    pub(crate) fn new(look: &Look) -> Self {
        let icon = look.icon_size as f32;
        let k = icon / REFERENCE_ICON;
        Self {
            metrics: Metrics {
                icon,
                gap: GAP * k,
                padding: PADDING * k,
                max_scale: if look.magnification {
                    look.magnified_size as f32 / 100.0
                } else {
                    1.0
                },
                reach: REACH,
                apart: 0.0,
            },
            vertical_padding: VERTICAL_PADDING * k,
            radius: RADIUS * k,
            dot: DOT * k,
            bottom_margin: look.bottom_margin as f32,
        }
    }

    /// The same dock with its last icon behind a line.
    pub(crate) fn with_last_apart(mut self, apart: bool) -> Self {
        self.metrics.apart = if apart { DIVIDER_ROOM } else { 0.0 };
        self
    }

    /// The dock with icons `icon_size` DIPs wide and the other settings at their defaults.
    #[cfg(test)]
    pub(crate) fn sized(icon_size: u32, magnification: bool) -> Self {
        Self::new(&Look {
            icon_size,
            magnification,
            magnified_size: store::settings::DEFAULT_MAGNIFIED_SIZE,
            bottom_margin: store::settings::DEFAULT_BOTTOM_MARGIN,
        })
    }

    /// The same dock with its icons shrunk, if needed, so `count` of them fit on a screen
    /// `width` DIPs wide. Spacing stays, so the row keeps its rhythm while the icons shrink.
    pub(crate) fn fitted(&self, count: usize, width: f32) -> Self {
        let available = width - 2.0 * SIDE_MARGIN;
        let metrics = self.metrics;
        if count == 0 || metrics.rest_width(count) <= available {
            return *self;
        }
        let n = count as f32;
        let gaps = n - 1.0 + metrics.apart;
        let icon = (available - 2.0 * metrics.padding - gaps * metrics.gap) / (n + metrics.apart);
        Self {
            metrics: Metrics {
                icon: icon.max(MIN_ICON),
                ..metrics
            },
            ..*self
        }
    }
}

/// The notification area's height next to a background `background` DIPs tall.
pub(crate) fn panel_height(background: f32) -> f32 {
    let extra = (background - PANEL_FULL_HEIGHT).max(0.0);
    background - extra * (1.0 - PANEL_GROWTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notification_area_grows_slower_than_a_large_dock() {
        assert_eq!(panel_height(46.0), 46.0);
        assert_eq!(panel_height(PANEL_FULL_HEIGHT), PANEL_FULL_HEIGHT);
        let large = panel_height(2.0 * PANEL_FULL_HEIGHT);
        assert!(large > PANEL_FULL_HEIGHT && large < 1.5 * PANEL_FULL_HEIGHT);
    }

    #[test]
    fn a_few_icons_keep_their_size() {
        let dock = Proportions::sized(48, true);
        assert_eq!(dock.fitted(8, 1920.0), dock);
    }

    #[test]
    fn many_icons_shrink_to_fit() {
        let dock = Proportions::sized(48, true);
        let fitted = dock.fitted(40, 1280.0);
        assert!(fitted.metrics.rest_width(40) <= 1280.0 - 2.0 * SIDE_MARGIN + 0.01);
        assert!(fitted.metrics.icon < 48.0);
        assert_eq!(fitted.radius, dock.radius);
    }

    #[test]
    fn icons_stop_shrinking_at_the_minimum() {
        let fitted = Proportions::sized(48, true).fitted(500, 800.0);
        assert_eq!(fitted.metrics.icon, MIN_ICON);
    }

    #[test]
    fn lengths_grow_with_the_icon() {
        let small = Proportions::sized(48, true);
        let large = Proportions::sized(96, true);
        assert_eq!(large.metrics.gap, 2.0 * small.metrics.gap);
        assert_eq!(large.radius, 2.0 * small.radius);
        assert_eq!(large.metrics.max_scale, small.metrics.max_scale);
    }

    #[test]
    fn without_magnification_the_tallest_icon_is_the_resting_one() {
        let dock = Proportions::sized(64, false);
        assert_eq!(dock.metrics.max_icon(), 64.0);
    }
}
