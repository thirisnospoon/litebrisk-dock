//! The notification area (ADR 0006): tray icons shown next to the clock, the rest hidden
//! under the arrow, dragging icons between the two, the quick settings button and the clock.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use domain::tap::Tap;
use platform::apps;
use platform::compose::RectF;
use platform::input::{self, KeyUse, KeyWatch, KeyboardLayout};
use platform::pictures;
use platform::shell::Pixels;
use platform::text::{Font, Fonts, Text};
use platform::tray::{self, IconImage, IconKey, MenuOwner, Press, TrayHost, TrayIcon};
use platform::window::{Button, Event, WindowRef};
use platform::{PointPx, RectPx};

use super::Dock;
use super::drops::APPS_FOLDER;
use super::lending::Lending;
use super::load::Loads;
use super::status::Status;
use crate::dock::day::{Click, Wish};
use crate::dock::flyout::PanelWatch;
use crate::dock::menu::{self, Command, Row};
use crate::dock::options::{self, Control, Page, SliderDrag, Switches};
use crate::dock::panel::{self, Entry, Grid, Part, Slot, Widths};
use crate::dock::scene::{
    Area, BatteryLook, OptionLook, OptionState, OverflowLook, PanelLook, SignLook,
};
use crate::dock::status::Sign;
use crate::dock::unfold::Unfold;
use crate::dock::wallpaper;
use crate::dock::worker::Job;
use crate::dock::{status, style};

pub(super) const CLOCK_TIMER: usize = 1;
pub(super) const TRAY_TIMER: usize = 2;
pub(super) const PANEL_TIMER: usize = 3;
pub(super) const LANGUAGE_TIMER: usize = 4;
pub(super) const GATHER_TIMER: usize = 5;
pub(super) const SHELL_TIMER: usize = 6;
pub(super) const COVER_TIMER: usize = 9;
/// After a key, or after the dock asked for another layout, it reads the layout this much
/// later: the window in front needs a moment to switch, and typing causes few reads.
const LANGUAGE_CHECK: Duration = Duration::from_millis(100);
const LANGUAGE_SETTINGS: &str = "ms-settings:regionlanguage";
/// Tray icons come in bursts (every program answers `TaskbarCreated` at once); they are shown
/// together once none has come for `TRAY_QUIET`, and at most `TRAY_WAIT` after the first.
const TRAY_QUIET: Duration = Duration::from_millis(150);
const TRAY_WAIT: Duration = Duration::from_millis(600);
/// Past the minute when the clock is redrawn, so a timer that fires a little early still
/// finds the new minute.
const CLOCK_MARGIN: Duration = Duration::from_millis(50);
/// Windows' own panels, opened from the notification area.
const QUICK_SETTINGS: &str = "ms-actioncenter:controlcenter/&showFooter=true";
/// The page of quick settings with the networks in reach.
const NETWORKS: &str = "ms-availablenetworks:";
const NOTIFICATIONS: &str = "ms-actioncenter:";
/// The window class of the quick settings panel.
const QUICK_SETTINGS_WINDOW: &str = "ControlCenterWindow";
/// How often and how many times the dock looks for the quick settings panel after opening
/// it; it shows within a few hundred milliseconds.
const PANEL_FOCUS_EVERY: Duration = Duration::from_millis(50);
const PANEL_FOCUS_TRIES: u32 = 40;
const VK_ESCAPE: u16 = 0x1B;

/// What shows above the arrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    /// The hidden icons, with the button that leads to the settings.
    Icons,
    /// The dock's settings.
    Settings,
}

/// The notification area's state.
pub(super) struct Notifications {
    /// `None` when the tray window could not be made; the clock and the button still show.
    /// This dock has no notification area: it is on another monitor than the main one.
    pub(super) absent: bool,
    pub(super) host: Option<TrayHost>,
    icons: Vec<TrayIcon>,
    /// Each icon's lasting name, by the index in `icons`.
    names: Vec<Option<String>>,
    /// Indexes in `icons`: kept shown, in the user's order, and the rest.
    shown: Vec<usize>,
    hidden: Vec<usize>,
    /// Each tray icon's pixels once drawn, with the copy they are drawn from.
    pub(super) pixels: HashMap<IconKey, (Arc<IconImage>, Option<Pixels>)>,
    fonts: Option<Fonts>,
    /// The texts at the current scale.
    texts: Option<Texts>,
    clock: (String, String),
    /// A newer version of the dock is out.
    pub(super) update_sign: bool,
    /// The battery, the sound and the network as last read.
    pub(super) status: Status,
    pub(super) load: Loads,
    /// The widths of the texts, in DIPs.
    widths: Widths,
    /// The keyboard layout of the window in front, as last read.
    language: KeyboardLayout,
    /// The layouts installed at the last look.
    layouts: Vec<KeyboardLayout>,
    /// The watch for keys that change between the layouts, and for the Windows key.
    keys: Option<KeyWatch>,
    windows_key: Tap,
    /// `LANGUAGE_TIMER` is running.
    checking_language: bool,
    slots: Vec<Slot>,
    grid: Grid,
    pub(super) view: View,
    /// Which of the settings show.
    pub(super) page: Page,
    /// The small pictures of the landscapes in one row, read when they first show.
    landscapes: Option<Pixels>,
    pub(super) switches: Switches,
    /// A setting's slider being dragged.
    pub(super) slider: Option<SliderDrag>,
    pub(super) hover: Option<Hit>,
    pressed: Option<(Hit, Button)>,
    /// The icon last clicked with the left button and when, to tell a double click.
    last_click: Option<(IconKey, Instant)>,
    /// Icons taken but not shown yet, and when the first of them came.
    pending: Option<(Vec<TrayIcon>, Instant)>,
    /// Whether the hidden icons are open, and how far they are, from 0 to 1.
    open: bool,
    pub(super) opening: Unfold,
    /// Whether a click makes the dock the active window.
    activatable: bool,
    /// The Windows panel last opened from a button, while it may be open.
    panel: PanelWatch,
    /// The window that was in front before the dock was.
    previous: Option<apps::WindowId>,
    /// A tray icon was pressed for its menu, whose program may have the focus.
    pub(super) lending: Option<Lending>,
    /// The button pressed while its panel was open, so the release only closes it.
    dismissing: Option<Part>,
    /// When a button last went down over the area.
    pressed_at: Instant,
    /// How many more times to look for the quick settings panel to give it the focus.
    focus_tries: u32,
    drag: Option<Drag>,
}

struct Texts {
    arrow_up: Text,
    arrow_down: Text,
    network: SignLook,
    sound: SignLook,
    quick_settings: Text,
    update: Text,
    battery: Option<BatteryLook>,
    time: Text,
    date: Text,
    /// The keyboard layout's name; none when Windows does not name its language.
    language: Option<Text>,
    language_width: f32,
    hint: Text,
    gear: Text,
    footer: Text,
    back: Text,
    /// Each setting's label, in the order of `Control::ALL`, the header's included.
    labels: Vec<(Control, Text)>,
}

/// What is under a point of the notification area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hit {
    /// A slot of the area next to the clock.
    Slot(usize),
    /// A hidden icon, by its entry.
    Cell(usize),
    /// The hidden icons' background between cells, or the settings' between rows.
    Overflow,
    /// The button under the hidden icons that opens the settings.
    Footer,
    /// A row of the settings.
    Option(Control),
    /// The corner of the screen past the area: shows the desktop.
    Corner,
}

/// An icon held with the left button. It is a click until the pointer moves past the
/// threshold, then a drag.
#[derive(Debug, Clone, Copy)]
struct Drag {
    icon: IconKey,
    start: PointPx,
    active: bool,
    target: Option<Target>,
}

/// Where a dragged icon would go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// Among the shown icons, at this index.
    Shown(usize),
    Hidden,
}

impl Notifications {
    pub(super) fn new(fonts: Option<Fonts>) -> Self {
        Self {
            absent: false,
            host: None,
            icons: Vec::new(),
            names: Vec::new(),
            shown: Vec::new(),
            hidden: Vec::new(),
            pixels: HashMap::new(),
            fonts,
            texts: None,
            clock: platform::clock::now(),
            update_sign: false,
            status: Status::default(),
            load: Loads::default(),
            widths: Widths::default(),
            language: input::current(),
            layouts: Vec::new(),
            keys: None,
            windows_key: Tap::default(),
            checking_language: false,
            slots: Vec::new(),
            grid: Grid::new(0),
            view: View::Icons,
            page: Page::default(),
            landscapes: None,
            switches: Switches::default(),
            slider: None,
            hover: None,
            pressed: None,
            last_click: None,
            pending: None,
            open: false,
            opening: Unfold::default(),
            activatable: false,
            panel: PanelWatch::default(),
            previous: None,
            lending: None,
            dismissing: None,
            pressed_at: Instant::now(),
            focus_tries: 0,
            drag: None,
        }
    }

    /// The icon of `key`, by its index in `icons`.
    fn index_of(&self, key: IconKey) -> Option<usize> {
        self.icons.iter().position(|icon| icon.key == key)
    }

    /// The icon being dragged, once it has moved.
    fn dragged(&self) -> Option<usize> {
        self.drag
            .filter(|drag| drag.active)
            .and_then(|drag| self.index_of(drag.icon))
    }

    /// The entries next to the clock: the shown icons, without one being dragged, and the
    /// gap where it would land.
    fn shown_entries(&self) -> Vec<Entry> {
        let dragged = self.dragged();
        let mut entries: Vec<Entry> = self
            .shown
            .iter()
            .filter(|&&i| Some(i) != dragged)
            .map(|&i| Entry::Icon(i))
            .collect();
        if let Some(Target::Shown(at)) = self.drag.and_then(|drag| drag.target) {
            entries.insert(at.min(entries.len()), Entry::Gap);
        }
        entries
    }

    /// The hidden entries, likewise.
    fn hidden_entries(&self) -> Vec<Entry> {
        let dragged = self.dragged();
        let mut entries: Vec<Entry> = self
            .hidden
            .iter()
            .filter(|&&i| Some(i) != dragged)
            .map(|&i| Entry::Icon(i))
            .collect();
        if self.drag.and_then(|drag| drag.target) == Some(Target::Hidden) {
            entries.push(Entry::Gap);
        }
        entries
    }

    fn pixels_of(&self, entry: Entry) -> Option<&Pixels> {
        match entry {
            Entry::Icon(index) => {
                let key = self.icons.get(index)?.key;
                self.pixels.get(&key)?.1.as_ref()
            }
            Entry::Gap => None,
        }
    }

    pub(super) fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// The Windows key being held now is part of a combination.
    pub(super) fn windows_key_combined(&mut self) {
        self.windows_key.other_used();
    }

    /// The icon at a slot or a cell.
    fn icon_at(&self, hit: Hit) -> Option<usize> {
        let entry = match hit {
            Hit::Slot(slot) => match self.slots.get(slot)?.part {
                Part::Tray(entry) => *self.shown_entries().get(entry)?,
                _ => return None,
            },
            Hit::Cell(cell) => *self.hidden_entries().get(cell)?,
            Hit::Overflow | Hit::Footer | Hit::Option(_) | Hit::Corner => return None,
        };
        match entry {
            Entry::Icon(index) => Some(index),
            Entry::Gap => None,
        }
    }

    /// Lays out the texts for `scale` and arranges the slots and the grid. Returns the
    /// area's width and the room the hidden icons need above it, in DIPs.
    pub(super) fn lay_out(&mut self, scale: f32, battery_percent: bool) -> (f32, f32) {
        let fonts = self.fonts.as_ref().filter(|_| !self.absent);
        let texts = fonts.and_then(|fonts| {
            let text = Font {
                family: style::TEXT_FONT,
                size: style::TEXT_SIZE * scale,
                weight: 400,
            };
            let strong = Font {
                size: style::STRONG_SIZE * scale,
                weight: style::STRONG_WEIGHT,
                ..text
            };
            let icon = |size: f32| Font {
                family: style::ICON_FONT,
                size: size * scale,
                weight: 400,
            };
            let name = |name: String| fonts.layout(&name, strong).ok();
            // Regular, so it stays quieter than the time.
            let plain = Font {
                size: style::STRONG_SIZE * scale,
                ..text
            };
            let letters = |name: String| fonts.layout(&name, plain).ok();
            let sign = |sign: Sign| {
                let glyph = |glyph: Option<&str>| {
                    glyph
                        .map(|glyph| fonts.layout(glyph, icon(style::ICON_SIZE)))
                        .transpose()
                        .ok()
                };
                Some(SignLook {
                    faint: glyph(sign.faint)?,
                    lit: glyph(sign.lit)?,
                })
            };
            let (time, date) = &self.clock;
            Some(Texts {
                arrow_up: fonts
                    .layout(style::ARROW_UP_GLYPH, icon(style::ARROW_SIZE))
                    .ok()?,
                arrow_down: fonts
                    .layout(style::ARROW_DOWN_GLYPH, icon(style::ARROW_SIZE))
                    .ok()?,
                network: sign(self.status.network_sign())?,
                sound: sign(self.status.sound_sign())?,
                quick_settings: fonts
                    .layout(style::QUICK_SETTINGS_GLYPH, icon(style::ICON_SIZE))
                    .ok()?,
                update: fonts
                    .layout(style::UPDATE_GLYPH, icon(style::ICON_SIZE))
                    .ok()?,
                battery: match self.status.battery() {
                    Some(battery) => {
                        let supply = status::supply(&battery);
                        let percent = if battery_percent {
                            Some(name(format!("{}%", battery.percent))?)
                        } else {
                            None
                        };
                        Some(BatteryLook {
                            charge: f32::from(battery.percent.min(100)) / 100.0,
                            fill: style::battery_fill(supply),
                            sign: match style::battery_glyph(supply) {
                                Some((family, size, glyph)) => {
                                    let font = Font {
                                        family,
                                        ..icon(size)
                                    };
                                    Some(fonts.layout(glyph, font).ok()?)
                                }
                                None => None,
                            },
                            // Of the widest digits, so the area stays put as it changes.
                            percent_width: match &percent {
                                Some(percent) => {
                                    percent.width.max(name("88%".into())?.width)
                                        + style::BATTERY_SPACE * scale
                                }
                                None => 0.0,
                            },
                            percent,
                        })
                    }
                    None => None,
                },
                time: fonts.layout(time, strong).ok()?,
                date: fonts
                    .layout(
                        date,
                        Font {
                            size: style::DAY_SIZE * scale,
                            ..text
                        },
                    )
                    .ok()?,
                language: self.language.short_name().and_then(letters),
                // The widest of them all, so the clock stays put when the layout changes.
                language_width: self
                    .layouts
                    .iter()
                    .chain([&self.language])
                    .filter_map(|layout| Some(letters(layout.short_name()?)?.width))
                    .fold(0.0, f32::max),
                hint: fonts.layout(style::OVERFLOW_HINT, text).ok()?,
                gear: fonts
                    .layout(style::GEAR_GLYPH, icon(style::ICON_SIZE))
                    .ok()?,
                footer: fonts.layout(Control::Back.label(), text).ok()?,
                back: fonts
                    .layout(style::BACK_GLYPH, icon(style::ARROW_SIZE))
                    .ok()?,
                labels: Control::ALL
                    .into_iter()
                    .map(|control| Some((control, fonts.layout(control.label(), text).ok()?)))
                    .collect::<Option<_>>()?,
            })
        });
        self.widths = texts.as_ref().map_or_else(Widths::default, |t| Widths {
            language: t
                .language
                .as_ref()
                .map_or(0.0, |_| t.language_width / scale),
            battery: t.battery.as_ref().map_or(0.0, |battery| {
                battery.percent_width / scale + style::BATTERY.0 + style::BATTERY_CAP.0
            }),
            load: self.load.shown,
            update: self.update_sign,
            clock: t.time.width.max(t.date.width) / scale,
        });
        self.texts = texts;
        let (slots, width) = if self.texts.is_some() {
            panel::arrange(self.shown_entries().len(), self.widths)
        } else {
            (Vec::new(), 0.0)
        };
        let grid = Grid::new(self.hidden_entries().len());
        if slots != self.slots || grid != self.grid {
            self.hover = None;
            self.pressed = None;
        }
        self.slots = slots;
        self.grid = grid;
        if self.texts.is_some() {
            // Always room for the taller view, so the window does not change size, and the
            // dock in it does not jump, when a view or a short menu opens.
            let room = self.popup().1.max(self.page.most_height());
            (width, room + style::OVERFLOW_GAP)
        } else {
            (0.0, 0.0)
        }
    }

    /// The size of what shows above the arrow, in DIPs.
    fn popup(&self) -> (f32, f32) {
        match self.view {
            View::Icons => (self.grid.width, self.grid.height),
            View::Settings => (options::WIDTH, self.page.height()),
        }
    }

    /// `text` laid out at `scale` in the dock's text font.
    pub(super) fn text(&self, text: &str, scale: f32) -> Option<Text> {
        self.lay_out_text(text, style::TEXT_FONT, style::TEXT_SIZE * scale)
    }

    /// A glyph of the icon font, laid out at `scale`.
    /// `text` in the interface's font, shortened to `width` pixels.
    pub(super) fn label(&self, text: &str, width: f32, scale: f32) -> Option<Text> {
        let font = Font {
            family: style::TEXT_FONT,
            size: style::TEXT_SIZE * scale,
            weight: 400,
        };
        self.fonts.as_ref()?.layout_within(text, font, width).ok()
    }

    pub(super) fn glyph(&self, glyph: &str, scale: f32) -> Option<Text> {
        self.lay_out_text(glyph, style::ICON_FONT, style::ARROW_SIZE * scale)
    }

    /// A glyph as large as the signs of the area.
    pub(super) fn sign_glyph(&self, glyph: &str, scale: f32) -> Option<Text> {
        self.lay_out_text(glyph, style::ICON_FONT, style::ICON_SIZE * scale)
    }

    fn lay_out_text(&self, text: &str, family: &'static str, size: f32) -> Option<Text> {
        let font = Font {
            family,
            size,
            weight: 400,
        };
        self.fonts.as_ref()?.layout(text, font).ok()
    }

    /// Whether the tray icons have come and are drawn.
    pub(super) fn knows_tray(&self) -> bool {
        !self.icons.is_empty()
            && self.pending.is_none()
            && self.pixels.values().all(|(_, pixels)| pixels.is_some())
    }

    pub(super) fn stop_watching_keys(&mut self) {
        self.keys = None;
    }

    /// Sorts the icons into shown and hidden by the setting.
    fn split(&mut self, shown: &[String]) {
        (self.shown, self.hidden) = panel::split(&self.names, shown);
    }
}

impl Dock {
    /// The strip at the bottom of the monitor that the dock keeps for itself.
    pub(super) fn edge(&self) -> RectPx {
        RectPx {
            top: self.geometry.monitor.bottom - self.geometry.reserve,
            ..self.geometry.monitor
        }
    }

    /// Starts the notification area and asks programs for their icons.
    pub(super) fn start_tray(&mut self, window: WindowRef) {
        match TrayHost::start(window.waker()) {
            Ok(host) => {
                host.set_bounds(self.edge());
                self.notifications.host = Some(host);
            }
            Err(error) => self.log.warn(format_args!("notification area: {error}")),
        }
    }

    pub(super) fn claim_tray(&self) {
        if let Some(host) = &self.notifications.host {
            host.claim();
        }
    }

    /// Takes the tray icons if they changed, to show them with the rest of their burst.
    pub(super) fn poll_tray(&mut self, window: WindowRef) {
        let Some(icons) = self
            .notifications
            .host
            .as_ref()
            .and_then(TrayHost::take_icons)
        else {
            return;
        };
        let since = self
            .notifications
            .pending
            .take()
            .map_or_else(Instant::now, |(_, since)| since);
        self.notifications.pending = Some((icons, since));
        let wait = TRAY_WAIT.saturating_sub(since.elapsed()).min(TRAY_QUIET);
        window.set_timer(TRAY_TIMER, wait);
    }

    pub(super) fn show_tray_icons(&mut self, window: WindowRef) {
        window.kill_timer(TRAY_TIMER);
        let Some((icons, _)) = self.notifications.pending.take() else {
            return;
        };
        let area = &mut self.notifications;
        // A new copy of an icon replaces the pixels drawn from the old one.
        area.pixels.retain(|key, (image, _)| {
            icons.iter().any(|icon| {
                icon.key == *key && icon.image.as_ref().is_some_and(|i| Arc::ptr_eq(i, image))
            })
        });
        area.names = icons.iter().map(TrayIcon::lasting_name).collect();
        area.icons = icons;
        area.split(&self.settings.tray_shown);
        if let Some(drag) = area.drag
            && area.index_of(drag.icon).is_none()
        {
            self.cancel_drag(window);
        }
        self.request_tray_icons();
        self.relayout(window);
    }

    /// Asks for the pixels of tray icons that have none yet.
    pub(super) fn request_tray_icons(&mut self) {
        let Some(worker) = &self.worker else {
            return;
        };
        let size = (style::TRAY_ICON * self.geometry.scale).round() as u32;
        for icon in &self.notifications.icons {
            let Some(image) = &icon.image else {
                continue;
            };
            if self.notifications.pixels.contains_key(&icon.key) {
                continue;
            }
            self.notifications
                .pixels
                .insert(icon.key, (Arc::clone(image), None));
            worker.submit(Job::TrayIcon {
                generation: self.tray_generation,
                key: icon.key,
                image: Arc::clone(image),
                size,
            });
        }
    }

    /// Reads the clock, redraws it when the text changed, and sets the timer for the next
    /// minute.
    pub(super) fn update_clock(&mut self, window: WindowRef) {
        let now = platform::clock::now();
        if now != self.notifications.clock {
            self.notifications.clock = now;
            // The text can change width; the layout follows.
            self.relayout(window);
        }
        window.set_timer(
            CLOCK_TIMER,
            platform::clock::until_next_minute() + CLOCK_MARGIN,
        );
    }

    /// Draws the notification area into the scene as it is now.
    pub(super) fn show_panel(&mut self) {
        // Read before the scene is borrowed for drawing.
        let settings: Vec<(u32, bool, f32)> = Control::ALL
            .into_iter()
            .map(|control| {
                (
                    self.option_value(control),
                    self.option_enabled(control),
                    self.option_fraction(control),
                )
            })
            .collect();
        let labels: Vec<(Control, std::borrow::Cow<'static, str>)> = Control::ALL
            .into_iter()
            .filter_map(|control| Some((control, self.option_label(control)?)))
            .collect();
        if self.notifications.landscapes.is_none()
            && self.notifications.page.span(Control::Landscape).is_some()
        {
            self.notifications.landscapes = pictures::read_bytes(wallpaper::LANDSCAPES)
                .inspect_err(|error| self.log.warn(format_args!("{error}")))
                .ok();
        }
        let area = &mut self.notifications;
        for (control, &(value, _, _)) in Control::ALL.into_iter().zip(&settings) {
            let shows =
                area.open && area.view == View::Settings && area.page.span(control).is_some();
            // Between lines of pictures there is no way for the ring to go.
            let moves = shows && control != Control::Landscape;
            area.switches.aim(control, value as f32, moves);
        }
        let area = &self.notifications;
        let (Some(scene), Some(texts)) = (&mut self.scene, &area.texts) else {
            return;
        };
        let shown: Vec<Option<&Pixels>> = area
            .shown_entries()
            .into_iter()
            .map(|entry| area.pixels_of(entry))
            .collect();
        let hidden: Vec<Option<&Pixels>> = area
            .hidden_entries()
            .into_iter()
            .map(|entry| area.pixels_of(entry))
            .collect();
        let panel = PanelLook {
            slots: &area.slots,
            tray: &shown,
            arrow: if area.open {
                &texts.arrow_down
            } else {
                &texts.arrow_up
            },
            network: &texts.network,
            sound: &texts.sound,
            quick_settings: &texts.quick_settings,
            update: &texts.update,
            load: area.load.bars(),
            battery: texts.battery.as_ref(),
            language: texts.language.as_ref(),
            time: &texts.time,
            date: &texts.date,
        };
        let scale = self.geometry.scale;
        let values: Vec<Option<Text>> = Control::ALL
            .into_iter()
            .zip(&settings)
            .map(|(control, &(value, _, _))| {
                control
                    .steps()
                    .and_then(|_| area.text(&control.format(value), scale))
            })
            .collect();
        let choices: Vec<Vec<Text>> = Control::ALL
            .into_iter()
            .map(|control| {
                let names = control.choices().iter();
                names.filter_map(|name| area.text(name, scale)).collect()
            })
            .collect();
        let labels: Vec<(Control, Text)> = labels
            .into_iter()
            .filter_map(|(control, label)| Some((control, area.text(&label, scale)?)))
            .collect();
        let rows: Vec<OptionLook<'_>> = texts
            .labels
            .iter()
            .zip(values.iter().zip(&choices).zip(&settings))
            .filter_map(
                |((control, label), ((text, choices), &(value, enabled, fraction)))| {
                    let control = *control;
                    let other = labels.iter().find(|(one, _)| *one == control);
                    let label = other.map_or(label, |(_, other)| other);
                    let state = match (control, control.steps(), text) {
                        (Control::Back, ..) => return None,
                        (Control::Group(group), ..) => {
                            OptionState::Group(if area.page.is_open(group) {
                                &texts.arrow_up
                            } else {
                                &texts.arrow_down
                            })
                        }
                        (_, Some(_), text) => OptionState::Slider(fraction, text.as_ref()?),
                        (Control::Landscape, ..) => OptionState::Pictures {
                            strip: area.landscapes.as_ref()?,
                            name: choices.get(value as usize)?,
                            chosen: value as usize,
                            pictures: area.page.pictures(),
                        },
                        _ if !choices.is_empty() => {
                            OptionState::Choice(choices, area.switches.value(control))
                        }
                        (_, None, _) => OptionState::Toggle(area.switches.value(control)),
                    };
                    Some(OptionLook {
                        span: area.page.span(control)?,
                        extent: control.extent(),
                        control,
                        label,
                        state,
                        enabled,
                    })
                },
            )
            .collect();
        let overflow = match area.view {
            View::Icons => OverflowLook::Icons {
                grid: area.grid,
                tray: &hidden,
                hint: &texts.hint,
                gear: &texts.gear,
                footer: &texts.footer,
            },
            View::Settings => OverflowLook::Settings {
                back: &texts.back,
                title: &texts.labels[0].1,
                rows: &rows,
            },
        };
        let shown = scene
            .set_panel(&self.geometry, &panel)
            .and_then(|()| scene.set_overflow(&self.geometry, &overflow));
        if let Err(error) = shown {
            self.log.warn(format_args!("{error}"));
        }
        self.show_highlight();
        self.dirty = true;
    }

    /// The hidden icons' rectangle in client pixels, above the arrow and inside the area's
    /// right end.
    pub(super) fn overflow_rect(&self) -> RectF {
        let geometry = &self.geometry;
        let scale = geometry.scale;
        let (width, height) = self.notifications.popup();
        let (width, height) = ((width * scale).round(), (height * scale).round());
        let arrow = self
            .notifications
            .slots
            .first()
            .map_or(0.0, |slot| slot.center() * scale);
        let left = (geometry.panel_left + arrow - width / 2.0)
            .min(geometry.panel_right - width)
            .max(0.0)
            .round();
        let bottom = geometry.panel_top - (style::OVERFLOW_GAP * scale).round();
        RectF {
            left,
            top: bottom - height,
            right: left + width,
            bottom,
        }
    }

    /// Whether the hidden icons are open. While they close they let the pointer through.
    pub(super) fn notifications_open(&self) -> bool {
        self.notifications.open
    }

    /// Moves the hidden icons for this frame.
    pub(super) fn place_overflow(&mut self) -> platform::Result<()> {
        let rect = self.overflow_rect();
        self.notifications.opening.aim(rect);
        let look = self.notifications.opening.look(rect.bottom);
        let scene = self.scene.as_ref();
        scene.map_or(Ok(()), |scene| {
            let switches = &self.notifications.switches;
            scene.place_switches(|control| switches.value(control))?;
            scene.place_overflow(&look, rect, self.geometry.scale)
        })
    }

    pub(super) fn close_overflow(&mut self, window: WindowRef) {
        self.set_overflow_open(window, false);
    }

    /// Closes what is above the arrow because the user asked for that, and gives the focus back.
    /// Closed by a turn to another window, the focus is there already.
    fn dismiss_overflow(&mut self, window: WindowRef) {
        self.set_overflow_open(window, false);
        if apps::foreground() == window.id() {
            let previous = self.notifications.previous.take();
            self.refocus(previous);
        }
    }

    fn set_overflow_open(&mut self, window: WindowRef, open: bool) {
        if open == self.notifications.open {
            return;
        }
        // The hidden icons come first each time; the settings are a step from them.
        let reset = open && self.notifications.view != View::Icons;
        if reset {
            self.notifications.view = View::Icons;
        }
        self.end_lending(window);
        self.notifications.open = open;
        if open {
            self.notifications.opening.open();
        } else {
            self.notifications.opening.close();
        }
        // Active, the window hears when the user turns elsewhere, and gets Esc. The click on
        // the arrow has already made it active (see `set_activatable`); a drag that opens
        // them asks for it.
        self.set_activatable(window, open || self.notifications.hover.is_some());
        if open && !window.activate() {
            self.log
                .warn(format_args!("the hidden icons could not take the focus"));
        }
        if reset {
            self.relayout(window);
        } else {
            self.apply_hit_region(window);
            self.show_panel();
        }
    }

    /// What of the notification area is under a client point.
    fn hit(&self, point: PointPx) -> Option<Hit> {
        let (x, y) = (point.x as f32, point.y as f32);
        let geometry = &self.geometry;
        if self.notifications.open {
            let rect = self.overflow_rect();
            if x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom {
                let scale = geometry.scale;
                let (x, y) = ((x - rect.left) / scale, (y - rect.top) / scale);
                let grid = &self.notifications.grid;
                return Some(match self.notifications.view {
                    View::Icons if grid.on_footer(x, y) => Hit::Footer,
                    View::Icons => grid.cell_at(x, y).map_or(Hit::Overflow, Hit::Cell),
                    View::Settings => {
                        let page = self.notifications.page;
                        page.control_at(x, y).map_or(Hit::Overflow, Hit::Option)
                    }
                });
            }
        }
        let corner = self.corner();
        if x >= corner.left && x < corner.right && y >= corner.top && y < corner.bottom {
            return Some(Hit::Corner);
        }
        let inside = x >= geometry.panel_left
            && x < geometry.panel_right
            && y >= geometry.panel_top
            && y <= geometry.background_bottom;
        if !inside {
            return None;
        }
        let along = (x - geometry.panel_left) / geometry.scale;
        panel::slot_at(&self.notifications.slots, along).map(Hit::Slot)
    }

    /// The end of the strip right of the notification area, down to the corner of the screen.
    /// Empty without an area.
    pub(super) fn corner(&self) -> RectF {
        let geometry = &self.geometry;
        let shown = geometry.panel_right > geometry.panel_left;
        RectF {
            left: geometry.panel_right,
            top: geometry.panel_top,
            right: if shown {
                geometry.window.width() as f32
            } else {
                geometry.panel_right
            },
            bottom: geometry.window.height() as f32,
        }
    }

    /// The highlight's rectangle for a hit, in the coordinates of its area.
    fn highlight_rect(&self, hit: Hit) -> Option<(Area, RectF)> {
        let geometry = &self.geometry;
        let scale = geometry.scale;
        let inset = (3.0 * scale).round();
        match hit {
            Hit::Slot(index) => {
                let slot = self.notifications.slots.get(index)?;
                let left = (geometry.panel_left + slot.left * scale).round() + inset;
                Some((
                    Area::Panel,
                    RectF {
                        left,
                        top: geometry.panel_top + 2.0 * inset,
                        right: left + (slot.width * scale).round() - 2.0 * inset,
                        bottom: geometry.background_bottom - 2.0 * inset,
                    },
                ))
            }
            Hit::Cell(index) => {
                let (x, y) = self.notifications.grid.center(index);
                let half = style::OVERFLOW_CELL * scale / 2.0 - inset;
                Some((
                    Area::Overflow,
                    RectF {
                        left: x * scale - half,
                        top: y * scale - half,
                        right: x * scale + half,
                        bottom: y * scale + half,
                    },
                ))
            }
            Hit::Footer => {
                let (top, bottom) = self.notifications.grid.footer();
                let width = self.notifications.grid.width;
                Some((Area::Overflow, self.row_highlight(width, top, bottom)))
            }
            // Sliders show where they are by their knob; only what is clicked is lit.
            Hit::Option(control) if control.steps().is_none() => {
                let (top, bottom) = self.notifications.page.span(control)?;
                Some((
                    Area::Overflow,
                    self.row_highlight(options::WIDTH, top, bottom),
                ))
            }
            Hit::Corner => {
                let corner = self.corner();
                Some((
                    Area::Panel,
                    RectF {
                        left: corner.left + (2.0 * scale).round(),
                        right: corner.right - (2.0 * scale).round(),
                        bottom: geometry.background_bottom,
                        ..corner
                    },
                ))
            }
            Hit::Option(_) | Hit::Overflow => None,
        }
    }

    /// The highlight across a row from `top` to `bottom` of a view `width` DIPs wide, in its
    /// pixels.
    pub(super) fn row_highlight(&self, width: f32, top: f32, bottom: f32) -> RectF {
        let scale = self.geometry.scale;
        let side = style::OVERFLOW_PADDING * scale;
        let inset = (2.0 * scale).round();
        RectF {
            left: side.round(),
            top: (top * scale).round() + inset,
            right: (width * scale - side).round(),
            bottom: (bottom * scale).round() - inset,
        }
    }

    fn show_highlight(&mut self) {
        let Some(scene) = &self.scene else {
            return;
        };
        let area = &self.notifications;
        let pressed = area.pressed.map(|(hit, _)| hit);
        let lit = if area.drag.is_some_and(|drag| drag.active) {
            None
        } else {
            pressed.or(area.hover)
        };
        let lit = lit.and_then(|hit| self.highlight_rect(hit));
        let scale = self.geometry.scale;
        let mut shown = Ok(());
        for which in [Area::Panel, Area::Overflow] {
            let rect = lit.filter(|(a, _)| *a == which).map(|(_, rect)| rect);
            if shown.is_ok() {
                shown = scene.set_highlight(which, rect, pressed.is_some(), scale);
            }
        }
        if let Err(error) = shown {
            self.log.warn(format_args!("{error}"));
        }
        self.dirty = true;
    }

    pub(super) fn set_hover(&mut self, window: WindowRef, hover: Option<Hit>) {
        if hover != self.notifications.hover {
            self.notifications.hover = hover;
            self.show_highlight();
        }
        // Over the language the window in front keeps the focus: that is the window whose
        // layout a click changes.
        // Likewise over the corner: taking the focus would undo a shown desktop.
        let passes = hover
            .is_some_and(|hit| hit == Hit::Corner || self.part_at(hit) == Some(Part::Language));
        self.set_activatable(
            window,
            (hover.is_some() && !passes) || self.notifications.open,
        );
    }

    /// Whether a tray icon or a setting is being dragged.
    pub(super) fn is_dragging(&self) -> bool {
        let area = &self.notifications;
        area.slider.is_some() || area.drag.is_some_and(|drag| drag.active)
    }

    /// What the program of a tray icon says about it.
    pub(super) fn tray_tip(&self, hit: Hit) -> Option<&str> {
        let icon = self.notifications.icon_at(hit)?;
        Some(&self.notifications.icons.get(icon)?.tip)
    }

    /// The keyboard layout's full name.
    pub(super) fn language_name(&self) -> Option<String> {
        self.notifications.language.display_name()
    }

    /// Where a slot or a hidden icon is, in client pixels.
    pub(super) fn hit_rect(&self, hit: Hit) -> Option<RectF> {
        let geometry = &self.geometry;
        let scale = geometry.scale;
        match hit {
            Hit::Slot(index) => {
                let slot = self.notifications.slots.get(index)?;
                let left = geometry.panel_left + slot.left * scale;
                Some(RectF {
                    left,
                    top: geometry.panel_top,
                    right: left + slot.width * scale,
                    bottom: geometry.background_bottom,
                })
            }
            Hit::Cell(index) => {
                let popup = self.overflow_rect();
                let (x, y) = self.notifications.grid.center(index);
                let (x, y) = (popup.left + x * scale, popup.top + y * scale);
                let half = style::OVERFLOW_CELL * scale / 2.0;
                Some(RectF {
                    left: x - half,
                    top: y - half,
                    right: x + half,
                    bottom: y + half,
                })
            }
            Hit::Corner => Some(self.corner()),
            Hit::Footer | Hit::Option(_) | Hit::Overflow => None,
        }
    }

    pub(super) fn part_at(&self, hit: Hit) -> Option<Part> {
        match hit {
            Hit::Slot(slot) => self.notifications.slots.get(slot).map(|slot| slot.part),
            _ => None,
        }
    }

    /// A click on the notification area makes the dock the active window, as a click on the
    /// taskbar's does: the hidden icons then close when the user turns elsewhere, and a
    /// program whose icon was clicked may bring its menu to the front. A click on the row
    /// leaves the active window as it is.
    pub(super) fn set_activatable(&mut self, window: WindowRef, activatable: bool) {
        if activatable != self.notifications.activatable {
            self.notifications.activatable = activatable;
            window.set_activatable(activatable);
        }
    }

    /// Handles an event that belongs to the notification area. False when it does not, and
    /// the row handles it.
    pub(super) fn area_event(&mut self, window: WindowRef, event: &Event) -> bool {
        match *event {
            Event::PointerMove(point) if self.notifications.slider.is_some() => {
                self.move_slider(window, point);
                true
            }
            Event::ButtonUp(_, _) if self.notifications.slider.is_some() => {
                self.finish_slider(window);
                true
            }
            Event::PointerMove(point) if self.notifications.drag.is_some() => {
                self.move_drag(window, point);
                true
            }
            Event::PointerMove(point) => {
                let hit = self.hit(point);
                self.set_hover(window, hit);
                if hit.is_some() && self.pointer.take().is_some() {
                    // Over the area nothing grows; the row settles as if left.
                    self.hover.set_target(0.0);
                    self.dirty = true;
                }
                hit.is_some()
            }
            Event::PointerLeave => {
                if self.notifications.drag.is_none() {
                    self.notifications.pressed = None;
                    self.set_hover(window, None);
                }
                false
            }
            Event::ButtonDown(button, point) => match self.hit(point) {
                Some(hit) => {
                    self.press(window, hit, button, point);
                    true
                }
                None => false,
            },
            Event::ButtonUp(button, point) => {
                if self.notifications.drag.is_some_and(|drag| drag.active) {
                    self.drop_drag(window);
                    return true;
                }
                let Some((hit, pressed)) = self.notifications.pressed.take() else {
                    return self.hit(point).is_some();
                };
                self.notifications.drag = None;
                window.release_capture();
                self.show_highlight();
                if pressed == button {
                    self.release(window, hit, button, point);
                }
                true
            }
            Event::Activated { clicked, previous } => {
                let program_in_front = previous.is_some_and(apps::is_user_window);
                self.notifications
                    .panel
                    .activated(clicked, !program_in_front);
                // Back from an icon's menu, what was in front before it still counts.
                if self.notifications.lending.is_none() || program_in_front {
                    self.notifications.previous = previous;
                }
                self.end_lending(window);
                true
            }
            Event::Deactivated => {
                self.notifications.panel.deactivated(Instant::now());
                self.cancel_slider(window);
                if self.notifications.drag.is_none() && !self.lend_focus(window) {
                    self.set_overflow_open(window, false);
                }
                true
            }
            Event::Key(VK_ESCAPE) => {
                if self.notifications.slider.is_some() {
                    self.cancel_slider(window);
                } else if self.notifications.drag.is_some() {
                    self.cancel_drag(window);
                } else {
                    self.dismiss_overflow(window);
                }
                true
            }
            Event::CaptureLost => {
                self.cancel_slider(window);
                if self.notifications.drag.is_some_and(|drag| drag.active) {
                    self.cancel_drag(window);
                }
                true
            }
            _ => false,
        }
    }

    fn press(&mut self, window: WindowRef, hit: Hit, button: Button, point: PointPx) {
        if let (Hit::Option(control), Button::Left) = (hit, button)
            && let Some(steps) = control.steps()
        {
            if self.option_enabled(control) {
                self.start_slider(window, control, &steps, point);
            }
            return;
        }
        let panel_button = match (hit, button) {
            (Hit::Slot(slot), Button::Left) => self
                .notifications
                .slots
                .get(slot)
                .map(|slot| slot.part)
                .filter(|part| matches!(part, Part::Network | Part::QuickSettings)),
            _ => None,
        };
        self.notifications.pressed_at = Instant::now();
        let closes = self.notifications.panel.pressed(panel_button);
        self.notifications.dismissing = panel_button.filter(|_| closes);
        if closes {
            self.stop_focusing(window);
        }
        self.notifications.pressed = Some((hit, button));
        self.show_highlight();
        let icon = self.notifications.icon_at(hit);
        match (icon, button) {
            (Some(index), Button::Left) => {
                self.notifications.drag = Some(Drag {
                    icon: self.notifications.icons[index].key,
                    start: point,
                    active: false,
                    target: None,
                });
                window.capture();
            }
            (Some(index), Button::Right) => {
                let at = self.screen_point(hit);
                let icon = &self.notifications.icons[index];
                let lending = Lending::new(MenuOwner::of(icon), Instant::now());
                tray::press(icon, Press::RightDown, at);
                self.notifications.lending = Some(lending);
            }
            (None, _) => {}
        }
    }

    /// A button went up over the hit it went down on, or, for a tray icon, anywhere: its
    /// program hears the release as it heard the press.
    fn release(&mut self, window: WindowRef, hit: Hit, button: Button, point: PointPx) {
        let over = self.hit(point) == Some(hit);
        if let Some(index) = self.notifications.icon_at(hit) {
            let at = self.screen_point(hit);
            let icon = &self.notifications.icons[index];
            match button {
                Button::Left => {
                    let now = Instant::now();
                    let double = self.notifications.last_click.is_some_and(|(key, at)| {
                        key == icon.key && now - at <= tray::double_click_time()
                    });
                    self.notifications.last_click = (!double).then_some((icon.key, now));
                    let first = if double {
                        Press::LeftDouble
                    } else {
                        Press::LeftDown
                    };
                    tray::press(icon, first, at);
                    tray::press(icon, Press::LeftUp, at);
                    if matches!(hit, Hit::Cell(_)) && !double {
                        self.set_overflow_open(window, false);
                    }
                }
                Button::Right => tray::press(icon, Press::RightUp, at),
            }
            return;
        }
        let slot = match (hit, button, over) {
            (Hit::Slot(slot), _, _) => slot,
            (Hit::Footer, Button::Left, true) => return self.set_view(window, View::Settings),
            (Hit::Option(Control::Back), Button::Left, true) => {
                return self.set_view(window, View::Icons);
            }
            (Hit::Option(Control::Magnification), Button::Left, true) => {
                return self.toggle_magnification(window);
            }
            (Hit::Option(Control::EveryMonitor), Button::Left, true) => {
                return self.toggle_every_monitor();
            }
            (Hit::Option(Control::RecycleBin), Button::Left, true) => {
                return self.toggle_bin(window);
            }
            (Hit::Option(Control::NoticeCards), Button::Left, true) => {
                return self.toggle_notice_cards();
            }
            (Hit::Option(Control::QuickLook), Button::Left, true) => {
                return self.toggle_quick_look(window);
            }
            (Hit::Option(Control::LoadIcon), Button::Left, true) => {
                return self.toggle_load_icon(window);
            }
            (Hit::Option(Control::BatteryPercent), Button::Left, true) => {
                return self.toggle_battery_percent(window);
            }
            (Hit::Option(Control::WindowsKey), Button::Left, true) => {
                return self.toggle_windows_key(window);
            }
            (Hit::Option(Control::AltTab), Button::Left, true) => {
                return self.toggle_alt_tab(window);
            }
            (Hit::Option(Control::DockKeys), Button::Left, true) => {
                return self.toggle_dock_keys(window);
            }
            (Hit::Option(Control::LayoutPanel), Button::Left, true) => {
                return self.toggle_layout_panel(window);
            }
            (Hit::Option(Control::VolumePanel), Button::Left, true) => {
                return self.toggle_volume_panel(window);
            }
            (Hit::Option(Control::SwitchAnimation), Button::Left, true) => {
                return self.toggle_switch_animation();
            }
            (Hit::Option(Control::WindowPlaces), Button::Left, true) => {
                return self.toggle_window_places(window);
            }
            (Hit::Option(Control::SoftMenus), Button::Left, true) => {
                return self.toggle_soft_menus(window);
            }
            (Hit::Option(Control::BluetoothCard), Button::Left, true) => {
                return self.toggle_bluetooth_card(window);
            }
            (Hit::Option(Control::Group(group)), Button::Left, true) => {
                self.notifications.page.toggle(group);
                return self.relayout(window);
            }
            (Hit::Option(Control::Minimize), Button::Left, true) => {
                let choice = Control::Minimize.choice_at(self.along_options(point));
                return self.choose_minimize(window, choice);
            }
            (Hit::Option(Control::LivingWallpaper), Button::Left, true) => {
                return self.toggle_wallpaper(window);
            }
            (Hit::Option(Control::Landscape), Button::Left, true) => {
                let choice = self.landscape_at(point);
                return self.choose_landscape(window, choice);
            }
            (Hit::Option(Control::LandscapeWeather), Button::Left, true) => {
                return self.toggle_landscape_weather(window);
            }
            (Hit::Corner, Button::Left, true) => return self.shown_desktop.toggle(),
            (Hit::Corner, Button::Right, true) => return self.area_menu(window, point),
            (Hit::Option(Control::CheckUpdates), Button::Left, true) => {
                return self.toggle_update_check(window);
            }
            (Hit::Option(Control::IdleUpdates), Button::Left, true) => {
                if self.option_enabled(Control::IdleUpdates) {
                    self.toggle_idle_updates();
                }
                return;
            }
            (Hit::Option(Control::Autostart), Button::Left, true) => {
                return self.toggle_autostart();
            }
            _ => return,
        };
        if over {
            self.release_slot(window, slot, button);
        }
    }

    /// Does what a click on a slot does that holds no tray icon.
    pub(super) fn release_slot(&mut self, window: WindowRef, slot: usize, button: Button) {
        let hit = Hit::Slot(slot);
        if self.notifications.icon_at(hit).is_some() {
            // Only from the keyboard: a click has been told to the program already.
            return self.click_tray_icon(hit, button);
        }
        let Some(part) = self.part_at(hit) else {
            return;
        };
        match (part, button) {
            (Part::Arrow, Button::Left) => {
                if self.notifications.open {
                    self.dismiss_overflow(window);
                } else {
                    self.set_overflow_open(window, true);
                }
            }
            // A second click on the button closes its panel, as on the taskbar: the panel
            // closes itself on the press, and is not opened again on the release.
            (Part::Network | Part::QuickSettings, Button::Left)
                if self.notifications.dismissing.take() == Some(part) => {}
            (Part::QuickSettings, Button::Left) => self.open_panel(window, part, QUICK_SETTINGS),
            (Part::Network, Button::Left) => self.open_panel(window, part, NETWORKS),
            (Part::Clock, Button::Left) => self.click_clock(),
            (Part::Language, Button::Left) => self.next_language(window, apps::foreground()),
            (Part::Language, Button::Right) => self.language_menu(window, hit),
            (Part::Update, _) => self.update_menu(window),
            (Part::Battery, _) => self.ask_power_mode(),
            (Part::Load, _) => self.ask_busy(),
            (Part::Network, Button::Right) => self.network_menu(window),
            (Part::Sound, _) => self.ask_mixer(),
            (_, Button::Right) => {
                let at = self.screen_point(hit).x - self.geometry.window.left;
                self.area_menu(window, PointPx { x: at, y: 0 });
            }
            (Part::Tray(_), Button::Left) => {}
        }
    }

    fn click_tray_icon(&self, hit: Hit, button: Button) {
        let Some(index) = self.notifications.icon_at(hit) else {
            return;
        };
        let (down, up) = match button {
            Button::Left => (Press::LeftDown, Press::LeftUp),
            Button::Right => (Press::RightDown, Press::RightUp),
        };
        let at = self.screen_point(hit);
        let icon = &self.notifications.icons[index];
        tray::press(icon, down, at);
        tray::press(icon, up, at);
    }

    /// The screen point a program is told its icon was clicked at: the icon's center.
    fn screen_point(&self, hit: Hit) -> PointPx {
        let geometry = &self.geometry;
        let scale = geometry.scale;
        let (x, y) = match hit {
            Hit::Slot(slot) => (
                geometry.panel_left
                    + self
                        .notifications
                        .slots
                        .get(slot)
                        .map_or(0.0, |slot| slot.center() * scale),
                (geometry.panel_top + geometry.background_bottom) / 2.0,
            ),
            Hit::Cell(cell) => {
                let rect = self.overflow_rect();
                let (x, y) = self.notifications.grid.center(cell);
                (rect.left + x * scale, rect.top + y * scale)
            }
            Hit::Corner => {
                let corner = self.corner();
                (corner.left, corner.top)
            }
            Hit::Overflow | Hit::Footer | Hit::Option(_) => {
                let rect = self.overflow_rect();
                (rect.left, rect.top)
            }
        };
        PointPx {
            x: geometry.window.left + x as i32,
            y: geometry.window.top + y as i32,
        }
    }

    fn click_clock(&mut self) {
        let geometry = &self.geometry;
        let gap = (style::OVERFLOW_GAP * geometry.scale).round();
        let corner = (
            geometry.window.left + geometry.panel_right as i32,
            geometry.window.top + (geometry.panel_top - gap) as i32,
        );
        self.clock_click = self.place().map(|(monitor, _)| Click {
            monitor,
            corner,
            pressed: self.notifications.pressed_at,
            previous: apps::foreground(),
            town: self.settings.weather.clone(),
        });
    }

    pub(crate) fn take_clock_click(&mut self) -> Option<Click> {
        self.clock_click.take()
    }

    /// Does what the calendar asks for.
    pub(crate) fn grant(&mut self, window: WindowRef, wish: Wish) {
        match wish {
            Wish::Notifications => self.open_panel(window, Part::Clock, NOTIFICATIONS),
            Wish::Program(id) => self.submit(Job::Launch {
                name: format!("{APPS_FOLDER}{id}"),
                elevated: false,
            }),
            Wish::Page(address) => self.submit(Job::Launch {
                name: address.to_owned(),
                elevated: false,
            }),
            Wish::Town(town) => {
                self.settings.weather = town;
                self.save_settings();
                self.keep_wallpaper(window, false);
            }
        }
    }

    /// Opens one of Windows' panels and remembers which button did, so a second click on it
    /// closes the panel.
    fn open_panel(&mut self, window: WindowRef, part: Part, name: &str) {
        let Some(worker) = &self.worker else {
            return;
        };
        worker.submit(Job::Launch {
            name: name.to_owned(),
            elevated: false,
        });
        self.notifications.panel.opened(part, Instant::now());
        if part != Part::Clock {
            self.notifications.focus_tries = PANEL_FOCUS_TRIES;
            window.set_timer(PANEL_TIMER, PANEL_FOCUS_EVERY);
        } else {
            self.stop_focusing(window);
        }
    }

    /// Gives the quick settings panel the focus once it shows, as the taskbar does: it does
    /// not take it itself, and without it the panel does not close when the user clicks
    /// elsewhere, on its button included, or presses Esc.
    pub(super) fn focus_panel(&mut self, window: WindowRef) {
        let tries = &mut self.notifications.focus_tries;
        *tries = tries.saturating_sub(1);
        if *tries == 0 || apps::bring_forward_shown(QUICK_SETTINGS_WINDOW) {
            self.stop_focusing(window);
        }
    }

    fn stop_focusing(&mut self, window: WindowRef) {
        self.notifications.focus_tries = 0;
        window.kill_timer(PANEL_TIMER);
    }

    fn move_drag(&mut self, window: WindowRef, point: PointPx) {
        let Some(mut drag) = self.notifications.drag else {
            return;
        };
        let scale = self.geometry.scale;
        if !drag.active {
            let (dx, dy) = (
                (point.x - drag.start.x) as f32,
                (point.y - drag.start.y) as f32,
            );
            if dx.hypot(dy) < style::DRAG_THRESHOLD * scale {
                return;
            }
            drag.active = true;
            // Both are shown by the same layer.
            self.end_flight(window);
            self.notifications.pressed = None;
            let size = style::TRAY_ICON * scale * style::DRAG_SCALE;
            let pixels = self
                .notifications
                .index_of(drag.icon)
                .and_then(|index| self.notifications.pixels_of(Entry::Icon(index)));
            if let Some(scene) = &mut self.scene
                && let Err(error) = scene.set_ghost(pixels, size)
            {
                self.log.warn(format_args!("{error}"));
            }
        }
        if let Some(scene) = &self.scene
            && let Err(error) = scene.move_ghost(point.x as f32, point.y as f32)
        {
            self.log.warn(format_args!("{error}"));
        }
        self.dirty = true;
        let target = self.drop_target(point);
        if target == Some(Target::Hidden) {
            if self.notifications.open {
                self.set_view(window, View::Icons);
            } else {
                self.set_overflow_open(window, true);
            }
        }
        let changed = target != drag.target || !self.notifications.drag.is_some_and(|d| d.active);
        drag.target = target;
        self.notifications.drag = Some(drag);
        if changed {
            self.relayout(window);
        }
    }

    /// Where an icon dropped at a client point would go.
    fn drop_target(&self, point: PointPx) -> Option<Target> {
        let geometry = &self.geometry;
        let (x, y) = (point.x as f32, point.y as f32);
        if self.notifications.open {
            let rect = self.overflow_rect();
            if x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom {
                return Some(Target::Hidden);
            }
        }
        if matches!(self.hit(point), Some(Hit::Slot(0))) {
            return Some(Target::Hidden);
        }
        let near = y >= geometry.panel_top - style::OVERFLOW_GAP * geometry.scale
            && x >= geometry.panel_left
            && x < geometry.panel_right;
        if !near {
            return None;
        }
        let area = &self.notifications;
        let dragged = area.drag.and_then(|drag| area.index_of(drag.icon));
        let others = area.shown.iter().filter(|&&i| Some(i) != dragged).count();
        let from_right = (geometry.panel_right - x) / geometry.scale;
        Some(Target::Shown(panel::insertion(
            others,
            area.widths,
            from_right,
        )))
    }

    /// Puts the dragged icon where it was dropped and saves the order.
    fn drop_drag(&mut self, window: WindowRef) {
        let drag = self.notifications.drag.take();
        self.notifications.pressed = None;
        window.release_capture();
        self.hide_ghost();
        let area = &self.notifications;
        if let Some(drag) = drag
            && let Some(target) = drag.target
            && let Some(index) = area.index_of(drag.icon)
        {
            let mut order: Vec<usize> =
                area.shown.iter().copied().filter(|&i| i != index).collect();
            if let Target::Shown(at) = target {
                order.insert(at.min(order.len()), index);
            }
            let arranged: Vec<String> = order
                .iter()
                .filter_map(|&i| area.names.get(i).cloned().flatten())
                .collect();
            let present: Vec<String> = area.names.iter().flatten().cloned().collect();
            self.settings.tray_shown =
                panel::rearranged(&self.settings.tray_shown, &present, arranged);
            self.notifications.split(&self.settings.tray_shown);
            self.save_settings();
        }
        self.relayout(window);
    }

    fn cancel_drag(&mut self, window: WindowRef) {
        self.notifications.drag = None;
        self.notifications.pressed = None;
        window.release_capture();
        self.hide_ghost();
        self.relayout(window);
    }

    /// Reads the keyboard layout of the window in front and shows it when it changed.
    pub(super) fn update_language(&mut self, window: WindowRef) {
        if self.is_side() {
            return;
        }
        window.kill_timer(LANGUAGE_TIMER);
        self.notifications.checking_language = false;
        let others = self.read_layouts(window);
        if others {
            // Win+Space is taken only with something to turn to.
            self.watch_switching(window);
        }
        let current = input::current();
        if others || current != self.notifications.language {
            self.notifications.language = current;
            self.relayout(window);
        }
    }

    /// Reads what decides the area's width, for the first picture.
    pub(super) fn read_area(&mut self, window: WindowRef) {
        self.read_layouts(window);
        self.notifications.language = input::current();
        self.notifications.status.read_first();
    }

    /// Reads the layout in a moment, once for all the keys pressed until then.
    pub(super) fn check_language_soon(&mut self, window: WindowRef) {
        if !self.notifications.checking_language {
            self.notifications.checking_language = true;
            window.set_timer(LANGUAGE_TIMER, LANGUAGE_CHECK);
        }
    }

    /// Answers a key used in any program: it may have changed the layout, and a Windows key
    /// pressed alone opens or closes the launchpad (ADR 0010).
    pub(super) fn key_used(&mut self, window: WindowRef, key: KeyUse) {
        self.look_key(key);
        // Under a game nobody sees the layout; it is read when the dock is back.
        if self.notifications.layouts.len() > 1 && !self.covered {
            self.check_language_soon(window);
        }
        if !self.settings.windows_key {
            return;
        }
        let tap = &mut self.notifications.windows_key;
        match key {
            KeyUse::WindowsDown => {
                let combined = input::modifier_held();
                tap.down(combined);
                if !combined {
                    input::send_no_key();
                }
            }
            KeyUse::SpaceDown | KeyUse::TypingDown | KeyUse::OtherDown | KeyUse::OtherUp => {
                tap.other_used()
            }
            KeyUse::WindowsUp => {
                // Let go before the other key of a shortcut whose press was not heard.
                if tap.up() && !input::other_held() && !self.is_carrying() {
                    input::send_no_key();
                    self.click_launchpad();
                }
            }
        }
    }

    /// Reads which layouts are installed. Returns whether they are others than before.
    fn read_layouts(&mut self, window: WindowRef) -> bool {
        let layouts = input::installed().unwrap_or_default();
        if layouts == self.notifications.layouts {
            return false;
        }
        self.notifications.layouts = layouts;
        self.watch_keys(window);
        true
    }

    /// Hears of keys while there is more than one layout to switch between or the Windows key
    /// opens the launchpad. The dock hears of them from the keys it takes, while it takes any.
    pub(super) fn watch_keys(&mut self, window: WindowRef) {
        if self.is_side() {
            return;
        }
        let wanted = self.has_layouts() || self.settings.windows_key || self.settings.quick_look;
        if !wanted || self.taken_keys.is_some() {
            self.notifications.keys = None;
        } else if self.notifications.keys.is_none() {
            match KeyWatch::new(window) {
                Ok(watch) => self.notifications.keys = Some(watch),
                Err(error) => self.log.warn(format_args!("{error}")),
            }
        }
    }

    /// Switches the window in front to the next installed layout, as Win+Space does.
    pub(super) fn next_language(&mut self, window: WindowRef, target: Option<apps::WindowId>) {
        let installed = match input::installed() {
            Ok(installed) => installed,
            Err(error) => return self.log.warn(format_args!("{error}")),
        };
        if let Some(next) = input::next(&installed, self.notifications.language, true) {
            self.switch_language(window, target, next);
        }
    }

    /// Whether there is more than one layout.
    pub(super) fn has_layouts(&self) -> bool {
        self.notifications.layouts.len() > 1
    }

    pub(super) fn switch_language(
        &mut self,
        window: WindowRef,
        target: Option<apps::WindowId>,
        layout: KeyboardLayout,
    ) {
        match target {
            Some(target) if input::switch(target, layout) => {
                self.check_language_soon(window);
            }
            _ => self
                .log
                .warn(format_args!("no window in front to switch the layout of")),
        }
    }

    /// The installed layouts to choose from, and the language settings.
    fn language_menu(&mut self, window: WindowRef, hit: Hit) {
        let installed = match input::installed() {
            Ok(installed) => installed,
            Err(error) => return self.log.warn(format_args!("{error}")),
        };
        let mut rows: Vec<Row> = installed
            .into_iter()
            .map(|layout| Row {
                checked: layout == self.notifications.language,
                ..Row::new(
                    Command::Layout(layout),
                    layout
                        .display_name()
                        .unwrap_or_else(|| "Unknown".to_owned()),
                )
            })
            .collect();
        rows.push(Row {
            separated: true,
            ..Row::new(Command::Settings(LANGUAGE_SETTINGS), "Language settings")
        });
        let center = self.screen_point(hit).x - self.geometry.window.left;
        self.open_menu(window, rows, center as f32, self.geometry.panel_top);
    }

    /// Shows `rows` above the slot of `part`.
    pub(super) fn open_part_menu(&mut self, window: WindowRef, part: Part, rows: Vec<Row>) {
        let slot = self.notifications.slots.iter().find(|s| s.part == part);
        if let Some(center) = slot.map(Slot::center) {
            let center = self.geometry.panel_left + center * self.geometry.scale;
            self.open_menu(window, rows, center, self.geometry.panel_top);
        }
    }

    /// Whether the pointer is over the slot of `part`.
    pub(super) fn is_over(&self, part: Part) -> bool {
        let hover = self.notifications.hover;
        hover.is_some_and(|hit| self.part_at(hit) == Some(part))
    }

    /// The dock's menu, over the notification area.
    pub(super) fn area_menu(&mut self, window: WindowRef, at: PointPx) {
        let rows = vec![menu::exit_row()];
        self.open_menu(window, rows, at.x as f32, self.geometry.panel_top);
    }

    pub(super) fn open_settings_page(&self, page: &str) {
        if let Some(worker) = &self.worker {
            worker.submit(Job::Launch {
                name: page.to_owned(),
                elevated: false,
            });
        }
    }

    pub(super) fn hide_ghost(&mut self) {
        if let Some(scene) = &mut self.scene
            && let Err(error) = scene.set_ghost(None, 0.0)
        {
            self.log.warn(format_args!("{error}"));
        }
        self.dirty = true;
    }
}
