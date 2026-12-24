//! The dock's settings, shown in place of the hidden icons, as pure layout: a header that
//! leads back, then one row per setting. Lengths are in DIPs from the view's top-left corner.

use std::ops::RangeInclusive;

use store::settings::{BOTTOM_MARGINS, ICON_SIZES, MAGNIFIED_SIZES};

use super::style::OVERFLOW_PADDING;

pub(crate) const WIDTH: f32 = 264.0;
const HEADER: f32 = 32.0;
const SLIDER_ROW: f32 = 52.0;
const TOGGLE_ROW: f32 = 36.0;
/// Room left and right of a row's text and controls, inside the padding.
pub(crate) const INSET: f32 = 8.0;
/// A slider's label and value sit on a line this tall at the row's top; the track is
/// centred under it.
pub(crate) const LABEL_LINE: f32 = 26.0;
pub(crate) const TRACK_CENTER: f32 = 38.0;
pub(crate) const TOGGLE_WIDTH: f32 = 36.0;
pub(crate) const TOGGLE_HEIGHT: f32 = 20.0;

/// The label of [`Control::Autostart`] after Windows refused to change it.
pub(crate) const AUTOSTART_REFUSED: &str = "Start at sign-in refused";

/// A place in the view the user can point at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Control {
    /// The header: back to the hidden icons.
    Back,
    IconSize,
    Magnification,
    MagnifiedSize,
    BottomMargin,
    EveryMonitor,
    RecycleBin,
    BatteryPercent,
    WindowsKey,
    AltTab,
    DockKeys,
    LayoutPanel,
    Autostart,
    CheckUpdates,
    IdleUpdates,
}

/// The values a slider takes: every whole number in the range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Steps {
    pub(crate) range: RangeInclusive<u32>,
}

/// A slider being dragged: where its knob is, the value there, and the value it had.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SliderDrag {
    pub(crate) control: Control,
    pub(crate) from: u32,
    pub(crate) value: u32,
    /// The knob follows the pointer, between values too.
    pub(crate) fraction: f32,
}

impl Control {
    pub(crate) const ALL: [Self; 15] = [
        Self::Back,
        Self::IconSize,
        Self::Magnification,
        Self::MagnifiedSize,
        Self::BottomMargin,
        Self::EveryMonitor,
        Self::RecycleBin,
        Self::BatteryPercent,
        Self::WindowsKey,
        Self::AltTab,
        Self::DockKeys,
        Self::LayoutPanel,
        Self::Autostart,
        Self::CheckUpdates,
        Self::IdleUpdates,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Back => "Dock settings",
            Self::IconSize => "Icon size",
            Self::Magnification => "Magnification",
            Self::MagnifiedSize => "Magnified size",
            Self::BottomMargin => "Space below",
            Self::EveryMonitor => "Dock on every monitor",
            Self::RecycleBin => "Recycle Bin",
            Self::BatteryPercent => "Battery percentage",
            Self::WindowsKey => "Win key opens launchpad",
            Self::AltTab => "Alt+Tab with live pictures",
            Self::DockKeys => "Win+1 to 9 open dock apps",
            Self::LayoutPanel => "Languages on Win+Space",
            Self::Autostart => "Start at sign-in",
            Self::CheckUpdates => "Check for updates",
            Self::IdleUpdates => "Install updates when idle",
        }
    }

    /// The values of a slider; `None` for a control that is not one.
    pub(crate) fn steps(self) -> Option<Steps> {
        let range = match self {
            Self::IconSize => ICON_SIZES,
            Self::MagnifiedSize => MAGNIFIED_SIZES,
            Self::BottomMargin => BOTTOM_MARGINS,
            Self::Back
            | Self::Magnification
            | Self::EveryMonitor
            | Self::RecycleBin
            | Self::BatteryPercent
            | Self::WindowsKey
            | Self::AltTab
            | Self::DockKeys
            | Self::LayoutPanel
            | Self::Autostart
            | Self::CheckUpdates
            | Self::IdleUpdates => return None,
        };
        Some(Steps { range })
    }

    /// A slider's value as the user reads it.
    pub(crate) fn format(self, value: u32) -> String {
        match self {
            Self::MagnifiedSize => format!("{value}%"),
            _ => format!("{value} px"),
        }
    }

    fn height(self) -> f32 {
        match self {
            Self::Back => HEADER,
            Self::Magnification
            | Self::EveryMonitor
            | Self::RecycleBin
            | Self::BatteryPercent
            | Self::WindowsKey
            | Self::AltTab
            | Self::DockKeys
            | Self::LayoutPanel
            | Self::Autostart
            | Self::CheckUpdates
            | Self::IdleUpdates => TOGGLE_ROW,
            Self::IconSize | Self::MagnifiedSize | Self::BottomMargin => SLIDER_ROW,
        }
    }

    /// The row's top edge.
    pub(crate) fn top(self) -> f32 {
        OVERFLOW_PADDING
            + Self::ALL
                .iter()
                .take_while(|&&c| c != self)
                .map(|c| c.height())
                .sum::<f32>()
    }

    /// The row's top and bottom edges.
    pub(crate) fn span(self) -> (f32, f32) {
        let top = self.top();
        (top, top + self.height())
    }
}

/// The view's height.
pub(crate) fn height() -> f32 {
    let last = Control::ALL[Control::ALL.len() - 1];
    last.span().1 + OVERFLOW_PADDING
}

/// The row under a point, if any.
pub(crate) fn control_at(x: f32, y: f32) -> Option<Control> {
    if x < OVERFLOW_PADDING || x >= WIDTH - OVERFLOW_PADDING {
        return None;
    }
    Control::ALL.into_iter().find(|c| {
        let (top, bottom) = c.span();
        y >= top && y < bottom
    })
}

/// Where a row's text and controls start and end.
pub(crate) fn content() -> (f32, f32) {
    (OVERFLOW_PADDING + INSET, WIDTH - OVERFLOW_PADDING - INSET)
}

impl Steps {
    /// How far along the track `x` is, from 0 to 1.
    pub(crate) fn fraction_at(x: f32) -> f32 {
        let (left, right) = content();
        ((x - left) / (right - left)).clamp(0.0, 1.0)
    }

    /// The value at `fraction` along the track, to the nearest whole number.
    pub(crate) fn value_at(&self, fraction: f32) -> u32 {
        let (start, end) = (*self.range.start(), *self.range.end());
        let value = start + ((end - start) as f32 * fraction.clamp(0.0, 1.0)).round() as u32;
        value.min(end)
    }

    /// How far along the track `value` is, from 0 to 1.
    pub(crate) fn fraction(&self, value: u32) -> f32 {
        let (start, end) = (*self.range.start(), *self.range.end());
        if end == start {
            return 0.0;
        }
        (value.clamp(start, end) - start) as f32 / (end - start) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_follow_each_other_without_gaps() {
        for pair in Control::ALL.windows(2) {
            assert_eq!(pair[0].span().1, pair[1].span().0);
        }
        assert_eq!(Control::Back.top(), OVERFLOW_PADDING);
        assert_eq!(height(), Control::IdleUpdates.span().1 + OVERFLOW_PADDING);
    }

    #[test]
    fn each_row_is_found_under_its_middle() {
        let x = WIDTH / 2.0;
        for control in Control::ALL {
            let (top, bottom) = control.span();
            assert_eq!(control_at(x, (top + bottom) / 2.0), Some(control));
        }
        assert_eq!(control_at(x, 0.0), None);
        assert_eq!(control_at(x, height()), None);
        assert_eq!(control_at(0.0, Control::IconSize.top() + 1.0), None);
    }

    #[test]
    fn the_track_ends_give_the_range_ends() {
        let (left, right) = content();
        assert_eq!(Steps::fraction_at(left - 50.0), 0.0);
        assert_eq!(Steps::fraction_at(right + 50.0), 1.0);
        for control in Control::ALL {
            let Some(steps) = control.steps() else {
                continue;
            };
            assert_eq!(steps.value_at(0.0), *steps.range.start());
            assert_eq!(steps.value_at(1.0), *steps.range.end());
            assert_eq!(steps.fraction(*steps.range.end()), 1.0);
        }
    }

    #[test]
    fn every_whole_value_can_be_reached() {
        let steps = Control::IconSize.steps().unwrap();
        let (left, right) = content();
        let values: std::collections::BTreeSet<u32> = (0..=1000)
            .map(|i| {
                steps.value_at(Steps::fraction_at(
                    left + (right - left) * i as f32 / 1000.0,
                ))
            })
            .collect();
        assert_eq!(
            values.len(),
            (steps.range.end() - steps.range.start() + 1) as usize
        );
        assert_eq!(steps.value_at(0.5), 64);
        assert_eq!(steps.fraction(64), 0.5);
        assert!((steps.fraction(steps.value_at(0.3)) - 0.3).abs() < 1.0 / 64.0);
    }

    #[test]
    fn toggles_and_the_header_are_not_sliders() {
        assert_eq!(Control::Back.steps(), None);
        assert_eq!(Control::Magnification.steps(), None);
        assert_eq!(Control::WindowsKey.steps(), None);
        assert_eq!(Control::Autostart.steps(), None);
        assert_eq!(Control::MagnifiedSize.format(170), "170%");
        assert_eq!(Control::BottomMargin.format(6), "6 px");
    }
}
