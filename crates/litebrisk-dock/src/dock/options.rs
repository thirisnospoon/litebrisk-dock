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
/// The room between two of the pictures to choose from, and how wide they are for their height.
pub(crate) const PICTURE_GAP: f32 = 6.0;
const PICTURE_SHAPE: f32 = 1.6;
/// A monitor lower than this, in DIPs, has no room for large ones.
const LOW: f32 = 840.0;
pub(crate) const TOGGLE_WIDTH: f32 = 36.0;
pub(crate) const TOGGLE_HEIGHT: f32 = 20.0;

/// The label of [`Control::Autostart`] after Windows refused to change it.
pub(crate) const AUTOSTART_REFUSED: &str = "Start at sign-in refused";

/// The labels of [`Control::LivingWallpaper`] while it is not simply on or off.
pub(crate) const WALLPAPER_FAILED: &str = "Wallpaper could not be drawn";
pub(crate) const WALLPAPER_SLIDESHOW: &str = "Turn off the slideshow first";
/// The label of [`Control::LandscapeWeather`] while there is no town.
pub(crate) const WEATHER_NO_TOWN: &str = "Weather: set a town in calendar";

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
    LoadIcon,
    WindowsKey,
    AltTab,
    DockKeys,
    LayoutPanel,
    VolumePanel,
    NoticeCards,
    QuickLook,
    Minimize,
    SwitchAnimation,
    WindowPlaces,
    SoftMenus,
    BluetoothCard,
    LivingWallpaper,
    Landscape,
    LandscapeWeather,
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
    Wallpaper,
    Windows,
    Cards,
    Keys,
    Updates,
}

impl Group {
    const ALL: [Self; 6] = [
        Self::Look,
        Self::Wallpaper,
        Self::Windows,
        Self::Cards,
        Self::Keys,
        Self::Updates,
    ];
}

/// Which rows show: at most one group is folded out, so the view stays short.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Page {
    open: Option<Group>,
    /// Whether it has to do with little height.
    low: bool,
}

/// How the pictures to choose from stand in lines under their label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pictures {
    pub(crate) across: usize,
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
    pub(crate) const ALL: [Self; 33] = [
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
        Self::LoadIcon,
        Self::Group(Group::Wallpaper),
        Self::LivingWallpaper,
        Self::Landscape,
        Self::LandscapeWeather,
        Self::Group(Group::Windows),
        Self::Minimize,
        Self::SwitchAnimation,
        Self::WindowPlaces,
        Self::SoftMenus,
        Self::Group(Group::Cards),
        Self::BluetoothCard,
        Self::VolumePanel,
        Self::NoticeCards,
        Self::QuickLook,
        Self::Group(Group::Keys),
        Self::WindowsKey,
        Self::AltTab,
        Self::DockKeys,
        Self::LayoutPanel,
        Self::Group(Group::Updates),
        Self::CheckUpdates,
        Self::IdleUpdates,
    ];

    /// The group a setting is folded into; `None` for one that always shows.
    pub(crate) fn group(self) -> Option<Group> {
        match self {
            Self::EveryMonitor | Self::RecycleBin | Self::BatteryPercent | Self::LoadIcon => {
                Some(Group::Look)
            }
            Self::LivingWallpaper | Self::Landscape | Self::LandscapeWeather => {
                Some(Group::Wallpaper)
            }
            Self::Minimize | Self::SwitchAnimation | Self::WindowPlaces | Self::SoftMenus => {
                Some(Group::Windows)
            }
            Self::BluetoothCard | Self::VolumePanel | Self::NoticeCards | Self::QuickLook => {
                Some(Group::Cards)
            }
            Self::WindowsKey | Self::AltTab | Self::DockKeys | Self::LayoutPanel => {
                Some(Group::Keys)
            }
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
            Self::LayoutPanel => "Language panel when switching",
            Self::VolumePanel => "Volume and brightness panel",
            Self::Minimize => "Minimize animation",
            Self::SwitchAnimation => "Smooth window switching",
            Self::NoticeCards => "Notification cards",
            Self::QuickLook => "Space shows the selected file",
            Self::LoadIcon => "Processor and memory",
            Self::WindowPlaces => "Remember window places",
            Self::SoftMenus => "Rounded system menus",
            Self::BluetoothCard => "Bluetooth connection card",
            Self::LivingWallpaper => "Living wallpaper",
            Self::Landscape => "Landscape",
            Self::LandscapeWeather => "Weather of your town",
            Self::Autostart => "Start at sign-in",
            Self::CheckUpdates => "Check for updates",
            Self::IdleUpdates => "Install updates when idle",
            Self::Group(Group::Look) => "Dock",
            Self::Group(Group::Wallpaper) => "Wallpaper",
            Self::Group(Group::Windows) => "Windows",
            Self::Group(Group::Cards) => "Cards and panels",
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
    /// [`MinimizeAnimation::ALL`](store::settings::MinimizeAnimation::ALL) and
    /// [`Landscape::ALL`](store::settings::Landscape::ALL); empty for a control that is no
    /// choice. Landscapes are shown as pictures.
    pub(crate) fn choices(self) -> &'static [&'static str] {
        match self {
            Self::Minimize => &["Shrink", "Genie", "Off"],
            Self::Landscape => &[
                "Mountains",
                "Volcano",
                "Coast",
                "Canyon",
                "Forest",
                "Pillars",
                "Fjord",
                "Glacier",
                "Basalt",
            ],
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

    fn height(self, pictures: Pictures) -> f32 {
        match self {
            Self::Back => HEADER,
            Self::Landscape => LABEL_LINE + pictures.height_of(self.choices().len()),
            _ if self.steps().is_some() || !self.choices().is_empty() => SLIDER_ROW,
            _ => TOGGLE_ROW,
        }
    }
}

impl Pictures {
    /// The height of one, in DIPs.
    pub(crate) fn height(self) -> f32 {
        let (left, right) = Control::Landscape.extent();
        ((right - left) / self.across as f32 - PICTURE_GAP) / PICTURE_SHAPE
    }

    fn height_of(self, count: usize) -> f32 {
        count.div_ceil(self.across) as f32 * (self.height() + PICTURE_GAP)
    }

    /// Which of `count` is at `x`, `y` below the top of the row; past an edge, the one at that
    /// edge.
    pub(crate) fn at(self, x: f32, y: f32, count: usize) -> usize {
        let (left, right) = Control::Landscape.extent();
        let across = (x - left) / (right - left) * self.across as f32;
        let line = (y - LABEL_LINE) / (self.height() + PICTURE_GAP);
        let column = (across.max(0.0) as usize).min(self.across - 1);
        (line.max(0.0) as usize * self.across + column).min(count.saturating_sub(1))
    }
}

impl Page {
    /// Makes do with a monitor `height` DIPs high.
    pub(crate) fn fit(&mut self, height: f32) {
        self.low = height < LOW;
    }

    pub(crate) fn pictures(self) -> Pictures {
        Pictures {
            across: if self.low { 5 } else { 3 },
        }
    }

    /// The rows from the top, each with its top and bottom edges.
    pub(crate) fn rows(self) -> impl Iterator<Item = (Control, (f32, f32))> {
        Control::ALL
            .into_iter()
            .filter(move |control| control.group().is_none_or(|group| self.open == Some(group)))
            .scan(OVERFLOW_PADDING, move |bottom, control| {
                let top = *bottom;
                *bottom += control.height(self.pictures());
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
    pub(crate) fn most_height(self) -> f32 {
        Group::ALL
            .into_iter()
            .map(|group| {
                let page = Self {
                    open: Some(group),
                    ..self
                };
                page.height()
            })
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

    fn pages() -> impl Iterator<Item = Page> {
        let groups = Group::ALL.into_iter().map(Some);
        std::iter::once(None)
            .chain(groups)
            .flat_map(|open| [false, true].map(|low| Page { open, low }))
    }

    #[test]
    fn rows_follow_each_other_without_gaps() {
        for page in pages() {
            let spans: Vec<(f32, f32)> = page.rows().map(|(_, span)| span).collect();
            assert!(spans.windows(2).all(|pair| pair[0].1 == pair[1].0));
            assert_eq!(spans[0].0, OVERFLOW_PADDING);
            assert_eq!(page.height(), spans[spans.len() - 1].1 + OVERFLOW_PADDING);
            assert!(page.height() <= page.most_height());
        }
    }

    #[test]
    fn each_row_is_found_under_its_middle() {
        let x = WIDTH / 2.0;
        for page in pages() {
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
            assert!(pages().any(|page| page.span(control).is_some()));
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
        assert_eq!(
            Control::Landscape.choices().len(),
            store::settings::Landscape::ALL.len()
        );
    }

    #[test]
    fn each_picture_is_found_under_its_middle() {
        let (left, right) = Control::Landscape.extent();
        let count = Control::Landscape.choices().len();
        for pictures in [Pictures { across: 3 }, Pictures { across: 5 }] {
            let (width, height) = (
                (right - left) / pictures.across as f32,
                pictures.height() + PICTURE_GAP,
            );
            for picture in 0..count {
                let x = left + width * ((picture % pictures.across) as f32 + 0.5);
                let y = LABEL_LINE + height * ((picture / pictures.across) as f32 + 0.5);
                assert_eq!(pictures.at(x, y, count), picture);
            }
            assert_eq!(pictures.at(0.0, 0.0, count), 0);
            assert_eq!(pictures.at(WIDTH, 1000.0, count), count - 1);
        }
    }

    /// 1920 x 1080 at 150% has 720 DIPs, and the dock needs some of them.
    #[test]
    fn the_longest_page_fits_a_small_laptop() {
        let mut page = Page::default();
        page.fit(720.0);
        assert!(page.most_height() <= 660.0, "{}", page.most_height());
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
