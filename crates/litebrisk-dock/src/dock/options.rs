//! The dock's settings, shown in place of the hidden icons, as pure layout: a header that
//! leads back, then one row per setting. Lengths are in DIPs from the view's top-left corner.

use std::ops::RangeInclusive;
use std::time::Duration;

use domain::spring::Spring;
use store::settings::{BOTTOM_MARGINS, ICON_SIZES, MAGNIFIED_SIZES};

use super::style::{OVERFLOW_PADDING, SWITCH_SETTLE};

pub(crate) const WIDTH: f32 = 264.0;
const HEADER: f32 = 32.0;
pub(crate) const HEADER_MIDDLE: f32 = OVERFLOW_PADDING + HEADER / 2.0;
const SLIDER_ROW: f32 = 52.0;
const TOGGLE_ROW: f32 = 36.0;
/// Room left and right of a row's text and controls, inside the padding.
pub(crate) const INSET: f32 = 8.0;
/// A slider's label and value sit on a line this tall at the row's top; the track is
/// centred under it.
pub(crate) const LABEL_LINE: f32 = 26.0;
pub(crate) const TRACK_CENTER: f32 = 38.0;
/// How much further in the labels of a group's settings begin.
pub(crate) const GROUP_INDENT: f32 = 12.0;
/// The height of the row of choices, centred on [`TRACK_CENTER`].
pub(crate) const CHOICE_HEIGHT: f32 = 22.0;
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
    VolumePanel,
    Minimize,
    SoftMenus,
    BluetoothCard,
    Autostart,
    CheckUpdates,
    IdleUpdates,
    /// The row that folds a group out.
    Group(Group),
}

/// Settings behind one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    Look,
    Keys,
    Updates,
}

/// Which rows show: at most one group is folded out, so the view stays short.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Page {
    open: Option<Group>,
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

/// Where the switches and choices are on their way to their values.
#[derive(Debug, Default)]
pub(crate) struct Switches(Vec<(Control, Spring)>);

impl Switches {
    /// `control` has `value` now. It goes there when it `shows`, and is there otherwise.
    pub(crate) fn aim(&mut self, control: Control, value: f32, shows: bool) {
        let at = self.0.iter().position(|(one, _)| *one == control);
        let at = at.unwrap_or_else(|| {
            self.0.push((control, Spring::new(value, SWITCH_SETTLE)));
            self.0.len() - 1
        });
        let spring = &mut self.0[at].1;
        if shows {
            spring.set_target(value);
        } else {
            *spring = Spring::new(value, SWITCH_SETTLE);
        }
    }

    pub(crate) fn value(&self, control: Control) -> f32 {
        let found = self.0.iter().find(|(one, _)| *one == control);
        found.map_or(0.0, |(_, spring)| spring.value())
    }

    pub(crate) fn step(&mut self, dt: Duration) {
        self.0.iter_mut().for_each(|(_, spring)| spring.step(dt));
    }

    pub(crate) fn is_settled(&self) -> bool {
        self.0.iter().all(|(_, spring)| spring.is_settled())
    }
}

impl Control {
    pub(crate) const ALL: [Self; 22] = [
        Self::Back,
        Self::IconSize,
        Self::Magnification,
        Self::MagnifiedSize,
        Self::BottomMargin,
        Self::Autostart,
        Self::Group(Group::Look),
        Self::EveryMonitor,
        Self::RecycleBin,
        Self::BatteryPercent,
        Self::Minimize,
        Self::SoftMenus,
        Self::BluetoothCard,
        Self::Group(Group::Keys),
        Self::WindowsKey,
        Self::AltTab,
        Self::DockKeys,
        Self::LayoutPanel,
        Self::VolumePanel,
        Self::Group(Group::Updates),
        Self::CheckUpdates,
        Self::IdleUpdates,
    ];

    /// The group a setting is folded into; `None` for one that always shows.
    pub(crate) fn group(self) -> Option<Group> {
        match self {
            Self::EveryMonitor
            | Self::RecycleBin
            | Self::BatteryPercent
            | Self::Minimize
            | Self::SoftMenus
            | Self::BluetoothCard => Some(Group::Look),
            Self::WindowsKey
            | Self::AltTab
            | Self::DockKeys
            | Self::LayoutPanel
            | Self::VolumePanel => Some(Group::Keys),
            Self::CheckUpdates | Self::IdleUpdates => Some(Group::Updates),
            Self::Back
            | Self::IconSize
            | Self::Magnification
            | Self::MagnifiedSize
            | Self::BottomMargin
            | Self::Autostart
            | Self::Group(_) => None,
        }
    }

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
            Self::LayoutPanel => "Language panel on Win+Space",
            Self::VolumePanel => "Volume and brightness panel",
            Self::Minimize => "Minimize animation",
            Self::SoftMenus => "Rounded system menus",
            Self::BluetoothCard => "Bluetooth connection card",
            Self::Autostart => "Start at sign-in",
            Self::CheckUpdates => "Check for updates",
            Self::IdleUpdates => "Install updates when idle",
            Self::Group(Group::Look) => "Dock and windows",
            Self::Group(Group::Keys) => "Keyboard",
            Self::Group(Group::Updates) => "Updates",
        }
    }

    /// The values of a slider; `None` for a control that is not one.
    pub(crate) fn steps(self) -> Option<Steps> {
        let range = match self {
            Self::IconSize => ICON_SIZES,
            Self::MagnifiedSize => MAGNIFIED_SIZES,
            Self::BottomMargin => BOTTOM_MARGINS,
            _ => return None,
        };
        Some(Steps { range })
    }

    /// What there is to choose from, left to right, in the order of
    /// [`MinimizeAnimation::ALL`](store::settings::MinimizeAnimation::ALL); empty for a control
    /// that is no choice.
    pub(crate) fn choices(self) -> &'static [&'static str] {
        match self {
            Self::Minimize => &["Shrink", "Genie", "Off"],
            _ => &[],
        }
    }

    /// Where the row's label and what is under it begin and end.
    pub(crate) fn extent(self) -> (f32, f32) {
        let (left, right) = content();
        let indent = if self.group().is_some() {
            GROUP_INDENT
        } else {
            0.0
        };
        (left + indent, right)
    }

    /// The choice at `x`; past an end, the one at that end.
    pub(crate) fn choice_at(self, x: f32) -> usize {
        let (left, right) = self.extent();
        let count = self.choices().len();
        let at = (x - left) / (right - left) * count as f32;
        (at.max(0.0) as usize).min(count.saturating_sub(1))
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
            _ if self.steps().is_some() || !self.choices().is_empty() => SLIDER_ROW,
            _ => TOGGLE_ROW,
        }
    }
}

impl Page {
    /// The rows from the top, each with its top and bottom edges.
    pub(crate) fn rows(self) -> impl Iterator<Item = (Control, (f32, f32))> {
        Control::ALL
            .into_iter()
            .filter(move |control| control.group().is_none_or(|group| self.open == Some(group)))
            .scan(OVERFLOW_PADDING, |bottom, control| {
                let top = *bottom;
                *bottom += control.height();
                Some((control, (top, *bottom)))
            })
    }

    /// A row's top and bottom edges, while it shows.
    pub(crate) fn span(self, control: Control) -> Option<(f32, f32)> {
        self.rows()
            .find_map(|(row, span)| (row == control).then_some(span))
    }

    pub(crate) fn height(self) -> f32 {
        let bottom = self.rows().last().map_or(0.0, |(_, (_, bottom))| bottom);
        bottom + OVERFLOW_PADDING
    }

    /// The height with the longest group folded out.
    pub(crate) fn most_height() -> f32 {
        [Group::Look, Group::Keys, Group::Updates]
            .into_iter()
            .map(|group| Self { open: Some(group) }.height())
            .fold(0.0, f32::max)
    }

    pub(crate) fn is_open(self, group: Group) -> bool {
        self.open == Some(group)
    }

    /// Folds a group out, and the one before it in.
    pub(crate) fn toggle(&mut self, group: Group) {
        self.open = (!self.is_open(group)).then_some(group);
    }

    /// The row under a point, if any.
    pub(crate) fn control_at(self, x: f32, y: f32) -> Option<Control> {
        if x < OVERFLOW_PADDING || x >= WIDTH - OVERFLOW_PADDING {
            return None;
        }
        self.rows()
            .find_map(|(control, (top, bottom))| (y >= top && y < bottom).then_some(control))
    }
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

    const PAGES: [Page; 4] = [
        Page { open: None },
        Page {
            open: Some(Group::Look),
        },
        Page {
            open: Some(Group::Keys),
        },
        Page {
            open: Some(Group::Updates),
        },
    ];

    #[test]
    fn rows_follow_each_other_without_gaps() {
        for page in PAGES {
            let spans: Vec<(f32, f32)> = page.rows().map(|(_, span)| span).collect();
            assert!(spans.windows(2).all(|pair| pair[0].1 == pair[1].0));
            assert_eq!(spans[0].0, OVERFLOW_PADDING);
            assert_eq!(page.height(), spans[spans.len() - 1].1 + OVERFLOW_PADDING);
            assert!(page.height() <= Page::most_height());
        }
    }

    #[test]
    fn each_row_is_found_under_its_middle() {
        let x = WIDTH / 2.0;
        for page in PAGES {
            for (control, (top, bottom)) in page.rows() {
                assert_eq!(page.control_at(x, (top + bottom) / 2.0), Some(control));
            }
            assert_eq!(page.control_at(x, 0.0), None);
            assert_eq!(page.control_at(x, page.height()), None);
            assert_eq!(page.control_at(0.0, page.height() / 2.0), None);
        }
    }

    #[test]
    fn every_setting_can_be_reached_and_one_group_is_open_at_a_time() {
        for control in Control::ALL {
            assert!(PAGES.iter().any(|page| page.span(control).is_some()));
        }
        let mut page = Page::default();
        assert_eq!(page.span(Control::AltTab), None);
        page.toggle(Group::Keys);
        assert!(page.span(Control::AltTab).is_some());
        page.toggle(Group::Updates);
        assert_eq!(page.span(Control::AltTab), None);
        page.toggle(Group::Updates);
        assert_eq!(page, Page::default());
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
    fn each_choice_is_found_under_its_middle() {
        let (left, right) = Control::Minimize.extent();
        let width = (right - left) / 3.0;
        for choice in 0..3 {
            let x = left + width * (choice as f32 + 0.5);
            assert_eq!(Control::Minimize.choice_at(x), choice);
        }
        assert_eq!(Control::Minimize.choice_at(0.0), 0);
        assert_eq!(Control::Minimize.choice_at(WIDTH), 2);
        assert_eq!(
            Control::Minimize.choices().len(),
            store::settings::MinimizeAnimation::ALL.len()
        );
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
