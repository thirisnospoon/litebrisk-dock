//! The visual tree: the row's background in three slices and one layer per icon, then the
//! notification area with a background of its own.
//!
//! Bitmaps are drawn once per device and scale; a frame only moves layers (ADR 0001). The
//! scene holds nothing the dock cannot rebuild, so after a lost device it is dropped and made
//! again.

use std::cell::Cell;
use std::time::Duration;

use domain::magnify::Layout;
use platform::apps::WindowId;
use platform::compose::{Canvas, Color, Compositor, Image, Layer, Paint, RectF, Transform};
use platform::live_layer::LiveLayer;
use platform::shell::Pixels;
use platform::taskband::{Marks, ProgressState};
use platform::text::{Font, Fonts, Text};
use platform::window::WindowRef;

use super::draw::{draw_background, rounded};
use super::geometry::Geometry;
use super::menu::{self, Reading, Row};
use super::options::{self, Control, Pictures};
use super::panel::{Grid, Part, Slot};
use super::previews::{self, Card};
use super::status::{LoadBars, Supply};
use super::style;
use super::unfold::{self, Look};

pub(crate) struct Scene {
    compositor: Compositor,
    /// Left cap, stretched middle, right cap. The background is a short image whose one-pixel
    /// middle column is stretched, so it can take any width without being redrawn.
    background: Background,
    panel: PanelLayers,
    overflow: Popup,
    menu: Popup,
    /// The switches and choices of the settings that show.
    switches: Vec<(Control, Switch)>,
    /// The windows of the app under the pointer.
    previews: Popup,
    pictures: Vec<LiveLayer>,
    /// The button that closes each window, and what lights it up.
    closes: Vec<(Layer, Layer)>,
    /// Says that letting the dragged icon go removes it.
    badge: Popup,
    /// Names what the pointer is on.
    tip: Popup,
    /// The icon being dragged, under the pointer.
    ghost: Layer,
    ghost_size: f32,
    /// Holds the tiles, so they can be replaced together when the items change.
    items: Layer,
    tiles: Vec<Tile>,
    /// The edge of an icon the pointer is away from, in pixels.
    rest: f32,
    /// The edge of the icon under the pointer.
    full: f32,
    dot: Image,
    /// The line before an icon set apart.
    divider: Layer,
    /// Takes the dot's place under an app that wants attention.
    bar: Image,
}

/// The notification area: its background, the highlight under the pointer, and a layer that
/// holds its content so it can be replaced at once.
struct PanelLayers {
    background: Background,
    highlight: Layer,
    content: Layer,
}

/// The hidden icons or a menu: one layer that moves and fades as a whole, holding a background drawn
/// at its size, the highlight and what it shows.
struct Popup {
    root: Layer,
    background: Layer,
    /// Holds the highlight and the content.
    inside: Layer,
    highlight: Layer,
    content: Layer,
    /// The size the background was drawn at, in pixels.
    drawn: Cell<(u32, u32)>,
}

/// Which edge of a popup its content keeps to while the popup changes its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    Top,
    Bottom,
}

/// Which highlight a rectangle is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Area {
    /// In client pixels.
    Panel,
    /// In pixels from the hidden icons' top-left corner.
    Overflow,
    /// In pixels from the menu's top-left corner.
    Menu,
    /// In pixels from the previews' top-left corner.
    Previews,
}

/// What the notification area shows.
pub(crate) struct PanelLook<'a> {
    pub(crate) slots: &'a [Slot],
    /// For each shown entry, its icon's pixels once drawn; none for a gap.
    pub(crate) tray: &'a [Option<&'a Pixels>],
    pub(crate) arrow: &'a Text,
    pub(crate) network: &'a SignLook,
    pub(crate) sound: &'a SignLook,
    pub(crate) quick_settings: &'a Text,
    pub(crate) update: &'a Text,
    /// None when it does not show.
    pub(crate) load: Option<LoadBars>,
    /// None without a battery.
    pub(crate) battery: Option<&'a BatteryLook>,
    /// The keyboard layout's name, when known.
    pub(crate) language: Option<&'a Text>,
    pub(crate) time: &'a Text,
    pub(crate) date: &'a Text,
}

/// A sign as glyphs of one size laid over each other.
pub(crate) struct SignLook {
    pub(crate) faint: Option<Text>,
    pub(crate) lit: Option<Text>,
}

/// The battery: the number, then a case filled as far as the charge.
pub(crate) struct BatteryLook {
    /// From 0 to 1.
    pub(crate) charge: f32,
    pub(crate) fill: Color,
    /// In the case: a bolt or a leaf.
    pub(crate) sign: Option<Text>,
    /// `None` when the user turned the number off.
    pub(crate) percent: Option<Text>,
    /// Room for the number and the space after it, in pixels, whatever its digits.
    pub(crate) percent_width: f32,
}

/// What the area above the arrow shows: the hidden icons or the dock's settings.
pub(crate) enum OverflowLook<'a> {
    Icons {
        grid: Grid,
        /// For each hidden entry, its icon's pixels once drawn; none for a gap.
        tray: &'a [Option<&'a Pixels>],
        /// Shown while no icon is hidden.
        hint: &'a Text,
        gear: &'a Text,
        footer: &'a Text,
    },
    Settings {
        back: &'a Text,
        title: &'a Text,
        rows: &'a [OptionLook<'a>],
    },
}

/// One setting as shown.
pub(crate) struct OptionLook<'a> {
    /// The row's top and bottom edges, in DIPs.
    pub(crate) span: (f32, f32),
    /// Where its label and what is under it begin and end, in DIPs.
    pub(crate) extent: (f32, f32),
    pub(crate) control: Control,
    pub(crate) label: &'a Text,
    pub(crate) state: OptionState<'a>,
    /// Whether it applies now; one that does not is dimmed and takes no input.
    pub(crate) enabled: bool,
}

pub(crate) enum OptionState<'a> {
    /// How far along the track, from 0 to 1, and the value as text.
    Slider(f32, &'a Text),
    /// How far on it is, from 0 to 1.
    Toggle(f32),
    /// The names to choose from, left to right, and the place of the chosen one, between two
    /// while it changes.
    Choice(&'a [Text], f32),
    /// Pictures to choose from, side by side in one, the name of the chosen one and its place.
    Pictures {
        strip: &'a Pixels,
        name: &'a Text,
        chosen: usize,
        pictures: Pictures,
    },
    /// The arrow that says which way a group folds.
    Group(&'a Text),
}

/// The parts of a setting that move when it changes, in pixels.
enum Switch {
    Toggle {
        /// The track while it is on, over that while it is off.
        track: Layer,
        knob: Layer,
        /// The knob while it is on, over that while it is off.
        dark: Layer,
        /// The knob's place while it is off, and how far it goes from there.
        at: (f32, f32),
        way: f32,
    },
    Choice {
        field: Layer,
        /// The names in the color for the raised field, cut off at its edges.
        names: Layer,
        at: (f32, f32),
        /// The width of one, and the height.
        size: (f32, f32),
    },
}

impl Switch {
    fn place(&self, value: f32) -> platform::Result<()> {
        match self {
            Self::Toggle {
                track,
                knob,
                dark,
                at,
                way,
            } => {
                track.set_opacity(value)?;
                dark.set_opacity(value)?;
                knob.set_transform(Transform::translate(at.0 + way * value, at.1))
            }
            Self::Choice {
                field,
                names,
                at,
                size,
            } => {
                let left = size.0 * value;
                field.set_transform(Transform::translate(at.0 + left, at.1))?;
                names.set_clip(Some(RectF {
                    left,
                    top: 0.0,
                    right: left + size.0,
                    bottom: size.1,
                }))
            }
        }
    }
}

/// What the previews of an app's windows show.
pub(crate) struct PreviewsLook<'a> {
    pub(crate) cards: &'a [Card],
    /// Of each card, its window and title.
    pub(crate) windows: &'a [WindowId],
    pub(crate) titles: &'a [Option<Text>],
    pub(crate) icon: Option<&'a Pixels>,
    pub(crate) close: Option<&'a Text>,
}

/// What a menu shows.
pub(crate) struct MenuLook<'a> {
    /// In DIPs.
    pub(crate) size: (f32, f32),
    pub(crate) rows: &'a [Row],
    /// Each row's label.
    pub(crate) labels: &'a [Text],
    /// The value of each level and reading.
    pub(crate) values: &'a [Option<Text>],
    pub(crate) check: &'a Text,
    /// For the button beside the volume.
    pub(crate) speaker: &'a Text,
}

/// Where an app has windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presence {
    Closed,
    /// Only on other virtual desktops.
    Elsewhere,
    Here,
}

/// One item: its icon and the dot shown under it while the app runs.
struct Tile {
    icon: Layer,
    /// The edge of the icon's image in pixels; 0 while it has none. Icons drawn for another
    /// size are scaled until they are drawn again.
    edge: f32,
    dot: Layer,
    presence: Presence,
    attention: bool,
    /// Over the icon, in the pixels of its image, so they grow with it.
    over: Layer,
    count: Option<Count>,
    marks: Marks,
}

/// The number of a badge. A picture scaled up blurs, so there is one for the icon at rest and one
/// for the largest it gets, which also serves the sizes between.
struct Count {
    layer: Layer,
    rest: Number,
    full: Number,
    shows_full: Cell<bool>,
}

struct Number {
    image: Image,
    width: f32,
    /// The edge of the icon it is drawn for.
    icon: f32,
}

/// The items that are not shown as they are in the row.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Marked {
    /// The button is held on it: dimmed.
    pub(crate) pressed: Option<usize>,
    /// In the air, without a slot in the layout.
    pub(crate) carried: Option<usize>,
    /// It has a slot, but its icon is still on its way there.
    pub(crate) landing: Option<usize>,
}

/// What the scene needs to show of an item.
#[derive(Clone, Copy)]
pub(crate) struct Tiling<'a> {
    pub(crate) icon: Option<&'a Pixels>,
    pub(crate) presence: Presence,
    /// Its app wants attention.
    pub(crate) attention: bool,
}

impl Scene {
    pub(crate) fn new(window: WindowRef, geometry: &Geometry) -> platform::Result<Self> {
        let compositor = Compositor::new(window)?;
        let background = Background::new(&compositor)?;
        let items = compositor.create_layer()?;
        compositor.root().add(&items)?;
        let divider = compositor.create_layer()?;
        compositor.root().add(&divider)?;
        let panel = PanelLayers {
            background: Background::new(&compositor)?,
            highlight: compositor.create_layer()?,
            content: compositor.create_layer()?,
        };
        compositor.root().add(&panel.highlight)?;
        compositor.root().add(&panel.content)?;
        let overflow = Popup::new(&compositor)?;
        let menu = Popup::new(&compositor)?;
        let previews = Popup::new(&compositor)?;
        let badge = Popup::new(&compositor)?;
        let tip = Popup::new(&compositor)?;
        let ghost = compositor.create_layer()?;
        compositor.root().add(&ghost)?;
        let dot = rounded(&compositor, 1.0, 1.0, 0.0, style::DOT_COLOR)?;
        let bar = rounded(&compositor, 1.0, 1.0, 0.0, style::ATTENTION_COLOR)?;
        let mut scene = Self {
            compositor,
            background,
            panel,
            overflow,
            menu,
            switches: Vec::new(),
            previews,
            pictures: Vec::new(),
            closes: Vec::new(),
            badge,
            tip,
            ghost,
            ghost_size: 0.0,
            items,
            tiles: Vec::new(),
            rest: 0.0,
            full: 0.0,
            dot,
            divider,
            bar,
        };
        scene.reshape(geometry)?;
        Ok(scene)
    }

    /// Draws the backgrounds and the dots for the dock's size in `geometry`. Icons keep their
    /// images, scaled, until they are given new ones.
    pub(crate) fn reshape(&mut self, geometry: &Geometry) -> platform::Result<()> {
        self.background.draw(
            &self.compositor,
            geometry.background_bottom - geometry.background_top,
            geometry.radius(),
        )?;
        self.panel.background.draw(
            &self.compositor,
            geometry.background_bottom - geometry.panel_top,
            geometry.panel_radius(),
        )?;
        let line = rounded(
            &self.compositor,
            geometry.scale.round().max(1.0),
            (geometry.metrics.icon * style::DIVIDER_HEIGHT * geometry.scale).round(),
            0.0,
            style::DIVIDER_FILL,
        )?;
        self.divider.set_image(Some(&line))?;
        self.dot = rounded(
            &self.compositor,
            geometry.dot,
            geometry.dot,
            geometry.dot / 2.0,
            style::DOT_COLOR,
        )?;
        self.bar = rounded(
            &self.compositor,
            (geometry.dot * style::ATTENTION_WIDTH).round(),
            geometry.dot,
            geometry.dot / 2.0,
            style::ATTENTION_COLOR,
        )?;
        self.rest = (geometry.metrics.icon * geometry.scale).round();
        self.full = (geometry.metrics.icon * geometry.metrics.max_scale * geometry.scale).round();
        let mut tiles = std::mem::take(&mut self.tiles);
        let drawn = tiles.iter_mut().try_for_each(|tile| {
            tile.dot.set_image(Some(self.mark(tile.attention)))?;
            self.draw_marks(tile)
        });
        self.tiles = tiles;
        drawn
    }

    fn mark(&self, attention: bool) -> &Image {
        if attention { &self.bar } else { &self.dot }
    }

    /// Marks the items whose apps want attention. Returns whether that changed anything.
    pub(crate) fn set_attention(&mut self, wanted: &[bool]) -> platform::Result<bool> {
        let mut changed = false;
        for index in 0..self.tiles.len().min(wanted.len()) {
            if self.tiles[index].attention != wanted[index] {
                self.tiles[index].attention = wanted[index];
                self.tiles[index]
                    .dot
                    .set_image(Some(self.mark(wanted[index])))?;
                changed = true;
            }
        }
        Ok(changed)
    }

    /// Replaces the tiles with one per item.
    pub(crate) fn set_items(&mut self, items: &[Tiling<'_>]) -> platform::Result<()> {
        self.items.clear()?;
        self.tiles.clear();
        for item in items {
            let icon = self.compositor.create_layer()?;
            let dot = self.compositor.create_layer()?;
            let over = self.compositor.create_layer()?;
            icon.add(&over)?;
            dot.set_image(Some(self.mark(item.attention)))?;
            self.items.add(&icon)?;
            self.items.add(&dot)?;
            let mut tile = Tile {
                icon,
                edge: 0.0,
                dot,
                presence: item.presence,
                attention: item.attention,
                over,
                count: None,
                marks: Marks::default(),
            };
            if let Some(pixels) = item.icon {
                self.show_icon(&mut tile, pixels)?;
            }
            self.tiles.push(tile);
        }
        Ok(())
    }

    pub(crate) fn set_icon(&mut self, index: usize, pixels: &Pixels) -> platform::Result<()> {
        let mut tiles = std::mem::take(&mut self.tiles);
        let shown = match tiles.get_mut(index) {
            Some(tile) => self.show_icon(tile, pixels),
            None => Ok(()),
        };
        self.tiles = tiles;
        shown
    }

    /// Shows what programs put on their icons. Returns whether that changed anything.
    pub(crate) fn set_marks(&mut self, marks: &[Marks]) -> platform::Result<bool> {
        let mut tiles = std::mem::take(&mut self.tiles);
        let mut changed = false;
        let mut drawn = Ok(());
        for (tile, marks) in tiles.iter_mut().zip(marks) {
            if tile.marks != *marks {
                tile.marks = marks.clone();
                changed = true;
                drawn = drawn.and(self.draw_marks(tile));
            }
        }
        self.tiles = tiles;
        drawn.map(|()| changed)
    }

    /// The badge in the icon's top right corner, the progress along its bottom.
    fn draw_marks(&self, tile: &mut Tile) -> platform::Result<()> {
        tile.over.clear()?;
        tile.count = None;
        if tile.edge <= 0.0 {
            return Ok(());
        }
        if let Some(progress) = tile.marks.progress {
            let height = (tile.edge * style::PROGRESS_HEIGHT).round().max(3.0);
            let width = (tile.edge * style::PROGRESS_WIDTH).round();
            let x = ((tile.edge - width) / 2.0).round();
            let y = (tile.edge * style::PROGRESS_BOTTOM).round() - height;
            let track = rounded(
                &self.compositor,
                width,
                height,
                height / 2.0,
                style::PROGRESS_TRACK,
            )?;
            self.place(&tile.over, &track, x, y)?;
            let (color, filled) = match progress.state {
                ProgressState::Running => (style::PROGRESS_COLOR, progress.percent),
                // Nothing moves on the dock for as long as a program is busy.
                ProgressState::Busy => (style::PROGRESS_BUSY_COLOR, 100),
                ProgressState::Paused => (style::ATTENTION_COLOR, progress.percent),
                ProgressState::Failed => (style::PROGRESS_FAILED_COLOR, progress.percent),
            };
            let length = (width * f32::from(filled) / 100.0).round().max(height);
            let bar = rounded(&self.compositor, length, height, height / 2.0, color)?;
            self.place(&tile.over, &bar, x, y)?;
        }
        if let Some(count) = tile.marks.count {
            tile.count = Some(self.draw_count(count, &tile.over)?);
        } else if let Some(badge) = &tile.marks.badge {
            let size = (tile.edge * style::APP_BADGE).round() as u32;
            let image = self
                .compositor
                .image_from_pixels(&badge.own_pixels()?, size, size)?;
            self.place(&tile.over, &image, tile.edge - size as f32, 0.0)?;
        }
        Ok(())
    }

    fn draw_count(&self, count: u32, over: &Layer) -> platform::Result<Count> {
        let words = if count > style::MOST_COUNTED {
            format!("{}+", style::MOST_COUNTED)
        } else {
            count.to_string()
        };
        let rest = self.draw_number(&words, self.rest)?;
        let full = self.draw_number(&words, self.full)?;
        let layer = self.compositor.create_layer()?;
        layer.set_image(Some(&rest.image))?;
        over.add(&layer)?;
        Ok(Count {
            layer,
            rest,
            full,
            shows_full: Cell::new(false),
        })
    }

    fn draw_number(&self, words: &str, icon: f32) -> platform::Result<Number> {
        let font = Font {
            family: style::TEXT_FONT,
            size: icon * style::COUNT_TEXT,
            weight: 700,
        };
        let text = Fonts::new()?.layout(words, font)?;
        let height = (icon * style::COUNT_HEIGHT).round().max(1.0);
        let width = (text.width + height * 0.6).round().max(height);
        let mut drawn = Ok(());
        let image = self
            .compositor
            .create_image(width as u32, height as u32, |canvas| {
                let whole = RectF {
                    left: 0.0,
                    top: 0.0,
                    right: width,
                    bottom: height,
                };
                drawn = canvas
                    .fill_round_rect(whole, height / 2.0, Paint::Solid(style::COUNT_COLOR))
                    .and_then(|()| {
                        let (x, y) = ((width - text.width) / 2.0, (height - text.height) / 2.0);
                        canvas.draw_text(&text, x, y.round(), style::TEXT_COLOR)
                    });
            })?;
        drawn?;
        Ok(Number { image, width, icon })
    }

    /// Puts the number in the upper right corner of an icon whose image shows `size` pixels large
    /// with its corner at `at`. At the sizes it is drawn for it is on whole pixels and not scaled.
    fn place_count(&self, tile: &Tile, size: f32, at: (f32, f32)) -> platform::Result<()> {
        let Some(count) = &tile.count else {
            return Ok(());
        };
        let grows = size >= self.rest + 0.5;
        let number = if grows { &count.full } else { &count.rest };
        if count.shows_full.replace(grows) != grows {
            count.layer.set_image(Some(&number.image))?;
        }
        let exact = (size - number.icon).abs() < 0.5;
        let grown = if exact { 1.0 } else { size / number.icon };
        let out = size * style::COUNT_OUT;
        let mut left = at.0 + size + out - number.width * grown;
        let mut top = at.1 - out;
        if exact {
            (left, top) = (left.round(), top.round());
        }
        // In the pixels of the icon's image, which are scaled with it.
        let scale = size / tile.edge;
        count.layer.set_transform(Transform {
            scale_x: grown / scale,
            scale_y: grown / scale,
            x: (left - at.0) / scale,
            y: (top - at.1) / scale,
        })
    }

    fn show_icon(&self, tile: &mut Tile, pixels: &Pixels) -> platform::Result<()> {
        let image = self
            .compositor
            .image_from_pixels(pixels, pixels.width, pixels.height)?;
        tile.icon.set_image(Some(&image))?;
        tile.edge = pixels.width as f32;
        self.draw_marks(tile)
    }

    /// Places everything for `layout`, which has a slot for every item but a carried one.
    /// `lifts` says how far items are above their places, in pixels.
    pub(crate) fn apply(
        &self,
        geometry: &Geometry,
        layout: &Layout,
        marked: Marked,
        lifts: &[(usize, f32)],
        panel_left: f32,
    ) -> platform::Result<()> {
        // Whole pixels, so the three parts meet exactly and their hard edges stay sharp. The ends
        // then move in pixel steps while the dock grows, which at the display's rate reads as
        // smooth.
        self.background.place(
            geometry.to_client(layout.left).floor(),
            geometry.to_client(layout.right).ceil(),
            geometry.background_top,
        )?;

        let metrics = &geometry.metrics;
        let last = layout.slots.last().filter(|_| metrics.apart > 0.0);
        if let Some(slot) = last {
            let room = metrics.gap + metrics.apart * metrics.pitch();
            let x = geometry.to_client(slot.center - (slot.size + room) / 2.0);
            let icon = metrics.icon * geometry.scale;
            let above = icon * (1.0 + style::DIVIDER_HEIGHT) / 2.0;
            self.divider.set_transform(Transform::translate(
                x.round(),
                (geometry.baseline - above).round(),
            ))?;
        }
        self.divider
            .set_opacity(if last.is_some() { 1.0 } else { 0.0 })?;

        let half_dot = geometry.dot / 2.0;
        if let Some(tile) = marked.carried.and_then(|index| self.tiles.get(index)) {
            tile.icon.set_opacity(0.0)?;
            tile.dot.set_opacity(0.0)?;
        }
        let in_row = self
            .tiles
            .iter()
            .enumerate()
            .filter(|(index, _)| marked.carried != Some(*index));
        for ((index, tile), slot) in in_row.zip(&layout.slots) {
            let size = slot.size * geometry.scale;
            let scale = if tile.edge > 0.0 {
                size / tile.edge
            } else {
                1.0
            };
            let center = geometry.to_client(slot.center);
            let lift = lifts
                .iter()
                .find(|(lifted, _)| *lifted == index)
                .map_or(0.0, |(_, lift)| *lift);
            tile.icon.set_transform(Transform {
                scale_x: scale,
                scale_y: scale,
                x: center - size / 2.0,
                y: geometry.baseline - size - lift,
            })?;
            let corner = (center - size / 2.0, geometry.baseline - size - lift);
            self.place_count(tile, size, corner)?;
            tile.icon.set_opacity(if marked.landing == Some(index) {
                0.0
            } else if marked.pressed == Some(index) {
                style::PRESSED_OPACITY
            } else {
                1.0
            })?;
            // Whole pixels keep the small dot round instead of smeared across two columns.
            tile.dot.set_transform(Transform::translate(
                (center - self.mark(tile.attention).width() as f32 / 2.0).round(),
                (geometry.dot_center - half_dot).round(),
            ))?;
            tile.dot.set_opacity(match tile.presence {
                Presence::Here => 1.0,
                Presence::Elsewhere => style::ELSEWHERE_OPACITY,
                Presence::Closed => 0.0,
            })?;
        }

        // The notification area's content keeps its place from the right end; while the
        // background widens to the new layout, the content shows only inside it.
        let left = panel_left.floor();
        self.panel
            .background
            .place(left, geometry.panel_right, geometry.panel_top)?;
        self.panel.content.set_clip(Some(RectF {
            left,
            top: geometry.panel_top,
            right: geometry.panel_right,
            bottom: geometry.background_bottom,
        }))?;
        Ok(())
    }

    /// Draws the notification area's content and places it, with its background.
    pub(crate) fn set_panel(
        &mut self,
        geometry: &Geometry,
        look: &PanelLook<'_>,
    ) -> platform::Result<()> {
        let shown = geometry.panel_right > geometry.panel_left;
        let opacity = if shown { 1.0 } else { 0.0 };
        for layer in &self.panel.background.layers {
            layer.set_opacity(opacity)?;
        }
        self.panel.content.clear()?;
        if !shown {
            return Ok(());
        }
        let middle = (geometry.panel_top + geometry.background_bottom) / 2.0;
        let icon = (style::TRAY_ICON * geometry.scale).round();
        for slot in look.slots {
            let center = geometry.panel_left + slot.center() * geometry.scale;
            let image = match slot.part {
                Part::Tray(index) => match look.tray.get(index).copied().flatten() {
                    Some(pixels) => {
                        self.compositor
                            .image_from_pixels(pixels, icon as u32, icon as u32)?
                    }
                    None => continue,
                },
                Part::Arrow => self.text_image(&[(look.arrow, style::TEXT_COLOR)])?,
                Part::Network => self.sign_image(look.network)?,
                Part::Sound => self.sign_image(look.sound)?,
                Part::QuickSettings => {
                    self.text_image(&[(look.quick_settings, style::TEXT_COLOR)])?
                }
                Part::Update => self.text_image(&[(look.update, style::UPDATE_COLOR)])?,
                Part::Battery => match look.battery {
                    Some(battery) => self.battery_image(battery, geometry.scale)?,
                    None => continue,
                },
                Part::Load => match look.load {
                    Some(bars) => self.load_image(bars, geometry.scale)?,
                    None => continue,
                },
                Part::Language => match look.language {
                    Some(name) => self.text_image(&[(name, style::TEXT_COLOR)])?,
                    None => continue,
                },
                Part::Clock => self.text_image(&[
                    (look.time, style::TEXT_COLOR),
                    (look.date, style::DAY_COLOR),
                ])?,
            };
            let layer = self.compositor.create_layer()?;
            layer.set_image(Some(&image))?;
            // Whole pixels keep text and small icons sharp.
            layer.set_transform(Transform::translate(
                (center - image.width() as f32 / 2.0).round(),
                (middle - image.height() as f32 / 2.0).round(),
            ))?;
            self.panel.content.add(&layer)?;
        }
        Ok(())
    }

    fn battery_image(&self, look: &BatteryLook, scale: f32) -> platform::Result<Image> {
        let shape = BatteryShape::new(look, scale);
        let (width, height) = (shape.cap.right as u32, shape.height as u32);
        let mut drawn = Ok(());
        let image = self
            .compositor
            .create_image(width, height, |canvas| drawn = shape.draw(canvas, look))?;
        drawn.map(|()| image)
    }

    /// The processors on the left, the memory on the right, filled from the bottom.
    fn load_image(&self, bars: LoadBars, scale: f32) -> platform::Result<Image> {
        let px = |dips: f32| (dips * scale).round();
        let (width, height) = (px(style::LOAD_BAR.0), px(style::LOAD_BAR.1));
        let step = width + px(style::LOAD_GAP);
        let mut drawn = Ok(());
        let image =
            self.compositor
                .create_image((step + width) as u32, height as u32, |canvas| {
                    drawn = [bars.cpu, bars.memory]
                        .into_iter()
                        .enumerate()
                        .try_for_each(|(index, steps)| {
                            let left = index as f32 * step;
                            let bar = RectF {
                                left,
                                top: 0.0,
                                right: left + width,
                                bottom: height,
                            };
                            let radius = width / 2.0;
                            canvas.fill_round_rect(
                                bar,
                                radius,
                                Paint::Solid(style::FAINT_COLOR),
                            )?;
                            let part = f32::from(steps) / f32::from(style::LOAD_STEPS);
                            let filled = RectF {
                                top: (height * (1.0 - part)).round(),
                                ..bar
                            };
                            let color = if steps >= style::LOAD_FULL {
                                style::battery_fill(Supply::Low)
                            } else {
                                style::TEXT_COLOR
                            };
                            canvas.clipped(filled, |canvas| {
                                canvas.fill_round_rect(bar, radius, Paint::Solid(color))
                            })
                        });
                })?;
        drawn.map(|()| image)
    }

    fn sign_image(&self, look: &SignLook) -> platform::Result<Image> {
        let glyphs = [
            (&look.faint, style::FAINT_COLOR),
            (&look.lit, style::TEXT_COLOR),
        ];
        let size = |of: fn(&Text) -> f32| {
            let sizes = glyphs
                .iter()
                .filter_map(|(glyph, _)| glyph.as_ref())
                .map(of);
            sizes.fold(1.0, f32::max).ceil() as u32
        };
        let mut drawn = Ok(());
        let image =
            self.compositor
                .create_image(size(|t| t.width), size(|t| t.height), |canvas| {
                    drawn = glyphs
                        .iter()
                        .filter_map(|(glyph, color)| Some((glyph.as_ref()?, *color)))
                        .try_for_each(|(glyph, color)| canvas.draw_text(glyph, 0.0, 0.0, color));
                })?;
        drawn.map(|()| image)
    }

    /// Lines of text in their colours, each centred, one under the other.
    fn text_image(&self, lines: &[(&Text, Color)]) -> platform::Result<Image> {
        let width = lines
            .iter()
            .map(|(t, _)| t.width)
            .fold(0.0, f32::max)
            .ceil();
        let height = lines.iter().map(|(t, _)| t.height).sum::<f32>().ceil();
        let mut failure = None;
        let image = self
            .compositor
            .create_image(width as u32, height as u32, |canvas| {
                let mut y = 0.0;
                for &(line, color) in lines {
                    let x = ((width - line.width) / 2.0).round();
                    if let Err(error) = canvas.draw_text(line, x, y, color) {
                        failure = Some(error);
                    }
                    y += line.height;
                }
            })?;
        match failure {
            Some(error) => Err(error),
            None => Ok(image),
        }
    }

    /// Shows a rounded highlight over `rect` of `area`, stronger while `pressed`, or none.
    pub(crate) fn set_highlight(
        &self,
        area: Area,
        rect: Option<RectF>,
        pressed: bool,
        scale: f32,
    ) -> platform::Result<()> {
        let layer = match area {
            Area::Panel => &self.panel.highlight,
            Area::Overflow => &self.overflow.highlight,
            Area::Menu => &self.menu.highlight,
            Area::Previews => &self.previews.highlight,
        };
        let Some(rect) = rect else {
            return layer.set_opacity(0.0);
        };
        let fill = if pressed {
            style::PRESSED_FILL
        } else {
            style::HOVER_FILL
        };
        let image = rounded(
            &self.compositor,
            (rect.right - rect.left).round(),
            (rect.bottom - rect.top).round(),
            style::HIGHLIGHT_RADIUS * scale,
            fill,
        )?;
        layer.set_image(Some(&image))?;
        layer.set_transform(Transform::translate(rect.left.round(), rect.top.round()))?;
        layer.set_opacity(1.0)
    }

    /// Draws the content above the arrow, and its background when its size changed.
    pub(crate) fn set_overflow(
        &mut self,
        geometry: &Geometry,
        look: &OverflowLook<'_>,
    ) -> platform::Result<()> {
        let scale = geometry.scale;
        self.overflow.content.clear()?;
        self.switches.clear();
        match look {
            OverflowLook::Icons {
                grid,
                tray,
                hint,
                gear,
                footer,
            } => self.draw_icons(grid, tray, hint, gear, footer, scale),
            OverflowLook::Settings {
                back, title, rows, ..
            } => self.draw_settings(back, title, rows, scale),
        }
    }

    fn draw_icons(
        &self,
        grid: &Grid,
        tray: &[Option<&Pixels>],
        hint: &Text,
        gear: &Text,
        footer: &Text,
        scale: f32,
    ) -> platform::Result<()> {
        let parent = &self.overflow.content;
        let (footer_top, footer_bottom) = grid.footer();
        if grid.count == 0 {
            let hint = self.text_image(&[(hint, style::DAY_COLOR)])?;
            self.place_centered(
                parent,
                &hint,
                grid.width / 2.0 * scale,
                footer_top / 2.0 * scale,
            )?;
        }
        let icon = (style::TRAY_ICON * scale).round() as u32;
        for (index, pixels) in tray.iter().enumerate() {
            let Some(pixels) = pixels else {
                continue;
            };
            let image = self.compositor.image_from_pixels(pixels, icon, icon)?;
            let (x, y) = grid.center(index);
            self.place_centered(parent, &image, x * scale, y * scale)?;
        }
        // A hairline between the icons and the footer.
        self.draw_hairline(parent, grid.width, footer_top, scale)?;
        // The gear and its label, centred together.
        let gear = self.text_image(&[(gear, style::TEXT_COLOR)])?;
        let label = self.text_image(&[(footer, style::TEXT_COLOR)])?;
        let gap = (8.0 * scale).round();
        let total = gear.width() as f32 + gap + label.width() as f32;
        let left = (grid.width * scale - total) / 2.0;
        let middle = (footer_top + footer_bottom) / 2.0 * scale;
        self.place(parent, &gear, left, middle - gear.height() as f32 / 2.0)?;
        self.place(
            parent,
            &label,
            left + gear.width() as f32 + gap,
            middle - label.height() as f32 / 2.0,
        )
    }

    fn draw_settings(
        &mut self,
        back: &Text,
        title: &Text,
        rows: &[OptionLook<'_>],
        scale: f32,
    ) -> platform::Result<()> {
        let parent = &self.overflow.content.clone();
        let left = options::content().0 * scale;
        let middle = options::HEADER_MIDDLE * scale;
        let back = self.text_image(&[(back, style::TEXT_COLOR)])?;
        let title = self.text_image(&[(title, style::TEXT_COLOR)])?;
        self.place(parent, &back, left, middle - back.height() as f32 / 2.0)?;
        self.place(
            parent,
            &title,
            left + back.width() as f32 + (8.0 * scale).round(),
            middle - title.height() as f32 / 2.0,
        )?;
        for row in rows {
            let layer = self.compositor.create_layer()?;
            layer.set_opacity(if row.enabled {
                1.0
            } else {
                style::DISABLED_OPACITY
            })?;
            parent.add(&layer)?;
            let (top, bottom) = row.span;
            let (left, right) = (row.extent.0 * scale, row.extent.1 * scale);
            let label = self.text_image(&[(row.label, style::TEXT_COLOR)])?;
            match row.state {
                OptionState::Slider(fraction, value) => {
                    let line = (top + options::LABEL_LINE / 2.0) * scale;
                    self.place(&layer, &label, left, line - label.height() as f32 / 2.0)?;
                    let value = self.text_image(&[(value, style::DAY_COLOR)])?;
                    self.place(
                        &layer,
                        &value,
                        right - value.width() as f32,
                        line - value.height() as f32 / 2.0,
                    )?;
                    self.draw_slider(
                        &layer,
                        left,
                        right,
                        (top + options::TRACK_CENTER) * scale,
                        fraction,
                        scale,
                    )?;
                }
                OptionState::Choice(names, chosen) => {
                    let line = (top + options::LABEL_LINE / 2.0) * scale;
                    self.place(&layer, &label, left, line - label.height() as f32 / 2.0)?;
                    let middle = (top + options::TRACK_CENTER) * scale;
                    let switch = self.draw_choice(&layer, (left, right), middle, names, scale)?;
                    switch.place(chosen)?;
                    self.switches.push((row.control, switch));
                }
                OptionState::Pictures {
                    strip,
                    name,
                    chosen,
                    pictures,
                } => {
                    let line = (top + options::LABEL_LINE / 2.0) * scale;
                    self.place(&layer, &label, left, line - label.height() as f32 / 2.0)?;
                    let name = self.text_image(&[(name, style::DAY_COLOR)])?;
                    self.place(
                        &layer,
                        &name,
                        right - name.width() as f32,
                        line - name.height() as f32 / 2.0,
                    )?;
                    let line = (top + options::LABEL_LINE) * scale;
                    let count = row.control.choices().len();
                    self.draw_pictures(
                        &layer,
                        (left, right, line),
                        (strip, count, chosen),
                        pictures,
                        scale,
                    )?;
                }
                OptionState::Group(arrow) => {
                    let middle = (top + bottom) / 2.0 * scale;
                    self.place(&layer, &label, left, middle - label.height() as f32 / 2.0)?;
                    let arrow = self.text_image(&[(arrow, style::DAY_COLOR)])?;
                    self.place(
                        &layer,
                        &arrow,
                        right - arrow.width() as f32,
                        middle - arrow.height() as f32 / 2.0,
                    )?;
                }
                OptionState::Toggle(on) => {
                    let middle = (top + bottom) / 2.0 * scale;
                    self.place(&layer, &label, left, middle - label.height() as f32 / 2.0)?;
                    let width = (options::TOGGLE_WIDTH * scale).round();
                    let height = (options::TOGGLE_HEIGHT * scale).round();
                    let at = ((right - width).round(), (middle - height / 2.0).round());
                    let switch = self.draw_toggle(&layer, at, width, height)?;
                    switch.place(on)?;
                    self.switches.push((row.control, switch));
                }
            }
        }
        Ok(())
    }

    /// Moves the switches of the settings that show to where `value` says.
    pub(crate) fn place_switches(&self, value: impl Fn(Control) -> f32) -> platform::Result<()> {
        self.switches
            .iter()
            .try_for_each(|(control, switch)| switch.place(value(*control)))
    }

    /// `names` side by side between `left` and `right`, centred on `y`, with a raised field for
    /// the chosen one.
    fn draw_choice(
        &self,
        parent: &Layer,
        (left, right): (f32, f32),
        y: f32,
        names: &[Text],
        scale: f32,
    ) -> platform::Result<Switch> {
        let height = (options::CHOICE_HEIGHT * scale).round();
        let at = (left.round(), (y - height / 2.0).round());
        let radius = style::HIGHLIGHT_RADIUS * scale;
        let width = (right - left).round();
        let field = rounded(&self.compositor, width, height, radius, style::BUTTON_FILL)?;
        self.place(parent, &field, at.0, at.1)?;
        let each = width / names.len().max(1) as f32;
        let layer = || self.compositor.create_layer();
        let (light, raised, dark) = (layer()?, layer()?, layer()?);
        let field = rounded(&self.compositor, each, height, radius, style::VALUE_FILL)?;
        raised.set_image(Some(&field))?;
        for (layer, color) in [(&light, style::TEXT_COLOR), (&dark, style::KNOB_ON_FILL)] {
            layer.set_transform(Transform::translate(at.0, at.1))?;
            for (index, name) in names.iter().enumerate() {
                let name = self.text_image(&[(name, color)])?;
                let x = each * index as f32 + (each - name.width() as f32) / 2.0;
                self.place(layer, &name, x, (height - name.height() as f32) / 2.0)?;
            }
        }
        for layer in [&light, &raised, &dark] {
            parent.add(layer)?;
        }
        Ok(Switch::Choice {
            field: raised,
            names: dark,
            at,
            size: (each, height),
        })
    }

    /// The `count` pictures of `strip` with round corners in lines between `left` and `right`,
    /// from `top` on, and a ring around the chosen one.
    fn draw_pictures(
        &self,
        parent: &Layer,
        (left, right, top): (f32, f32, f32),
        (strip, count, chosen): (&Pixels, usize, usize),
        pictures: Pictures,
        scale: f32,
    ) -> platform::Result<()> {
        let gap = options::PICTURE_GAP * scale;
        let step = (right - left) / pictures.across as f32;
        let (width, height) = ((step - gap).round(), (pictures.height() * scale).round());
        let place = |index: usize| {
            let column = (index % pictures.across) as f32;
            let line = (index / pictures.across) as f32;
            (
                (left + gap / 2.0 + step * column).round(),
                (top + gap / 2.0 + (height + gap) * line).round(),
            )
        };
        let all = self.compositor.image_from_pixels(
            strip,
            (width * count as f32) as u32,
            height as u32,
        )?;
        for index in 0..count {
            // The whole strip, of which the clip leaves one picture.
            let from = width * index as f32;
            let (x, y) = place(index);
            let picture = self.compositor.create_layer()?;
            picture.set_image(Some(&all))?;
            picture.set_transform(Transform::translate(x - from, y))?;
            let one = RectF {
                left: from,
                top: 0.0,
                right: from + width,
                bottom: height,
            };
            self.compositor
                .clip_round(&picture, one, style::PICTURE_RADIUS * scale)?;
            parent.add(&picture)?;
        }
        let line = (style::PICTURE_RING * scale).round().max(1.0);
        // Outside the picture, with a hairline of the background between them.
        let out = line + scale.round().max(1.0);
        let (ring_width, ring_height) = (width + 2.0 * out, height + 2.0 * out);
        let mut drawn = Ok(());
        let image =
            self.compositor
                .create_image(ring_width as u32, ring_height as u32, |canvas| {
                    let half = line / 2.0;
                    let rect = RectF {
                        left: half,
                        top: half,
                        right: ring_width - half,
                        bottom: ring_height - half,
                    };
                    let radius = style::PICTURE_RADIUS * scale + out - half;
                    drawn = canvas.stroke_round_rect(
                        rect,
                        radius,
                        line,
                        Paint::Solid(style::VALUE_FILL),
                    );
                })?;
        drawn?;
        let ring = self.compositor.create_layer()?;
        ring.set_image(Some(&image))?;
        let (x, y) = place(chosen);
        ring.set_transform(Transform::translate(x - out, y - out))?;
        parent.add(&ring)
    }

    /// A track from `left` to `right` centred on `y`, filled up to `fraction`, with its knob.
    fn draw_slider(
        &self,
        parent: &Layer,
        left: f32,
        right: f32,
        y: f32,
        fraction: f32,
        scale: f32,
    ) -> platform::Result<()> {
        let track = (style::TRACK_HEIGHT * scale).round().max(2.0);
        let top = (y - track / 2.0).round();
        let width = (right - left).round();
        let at = (left + width * fraction.clamp(0.0, 1.0)).round();
        let rail = rounded(
            &self.compositor,
            width,
            track,
            track / 2.0,
            style::TRACK_FILL,
        )?;
        self.place(parent, &rail, left, top)?;
        if at > left {
            let filled = rounded(
                &self.compositor,
                at - left,
                track,
                track / 2.0,
                style::VALUE_FILL,
            )?;
            self.place(parent, &filled, left, top)?;
        }
        let thumb = (style::THUMB * scale).round();
        let knob = rounded(
            &self.compositor,
            thumb,
            thumb,
            thumb / 2.0,
            style::KNOB_FILL,
        )?;
        self.place(parent, &knob, at - thumb / 2.0, y - thumb / 2.0)
    }

    /// A switch `width` by `height`; the knob is right and the track light while it is on, so
    /// the state does not rest on colour alone.
    fn draw_toggle(
        &self,
        parent: &Layer,
        (left, top): (f32, f32),
        width: f32,
        height: f32,
    ) -> platform::Result<Switch> {
        let inset = (3.0 * height / options::TOGGLE_HEIGHT).round();
        let edge = height - 2.0 * inset;
        let pill = |color| rounded(&self.compositor, width, height, height / 2.0, color);
        let disc = |color| rounded(&self.compositor, edge, edge, edge / 2.0, color);
        self.place(parent, &pill(style::TRACK_FILL)?, left, top)?;
        let layer = || self.compositor.create_layer();
        let (track, knob, dark) = (layer()?, layer()?, layer()?);
        track.set_image(Some(&pill(style::VALUE_FILL)?))?;
        track.set_transform(Transform::translate(left, top))?;
        knob.set_image(Some(&disc(style::KNOB_FILL)?))?;
        dark.set_image(Some(&disc(style::KNOB_ON_FILL)?))?;
        knob.add(&dark)?;
        parent.add(&track)?;
        parent.add(&knob)?;
        Ok(Switch::Toggle {
            track,
            knob,
            dark,
            at: (left + inset, top + inset),
            way: width - 2.0 * inset - edge,
        })
    }

    /// Adds a layer showing `image` with its top-left corner at (`x`, `y`), on whole pixels
    /// so text and small shapes stay sharp.
    fn place(&self, parent: &Layer, image: &Image, x: f32, y: f32) -> platform::Result<()> {
        let layer = self.compositor.create_layer()?;
        layer.set_image(Some(image))?;
        layer.set_transform(Transform::translate(x.round(), y.round()))?;
        parent.add(&layer)
    }

    fn place_centered(
        &self,
        parent: &Layer,
        image: &Image,
        x: f32,
        y: f32,
    ) -> platform::Result<()> {
        self.place(
            parent,
            image,
            x - image.width() as f32 / 2.0,
            y - image.height() as f32 / 2.0,
        )
    }

    /// Shows the hidden icons or the settings as `look` says; they belong in `to`.
    pub(crate) fn place_overflow(
        &self,
        look: &Look,
        to: RectF,
        scale: f32,
    ) -> platform::Result<()> {
        self.overflow
            .turn(&self.compositor, look, to, Hold::Top, scale)
    }

    /// Draws a menu's rows, and its background when its size changed.
    pub(crate) fn set_menu(&mut self, look: &MenuLook<'_>, scale: f32) -> platform::Result<()> {
        self.menu.content.clear()?;
        let parent = &self.menu.content;
        let (marks, labels) = menu::columns(look.rows);
        for (index, (row, label)) in look.rows.iter().zip(look.labels).enumerate() {
            let (top, bottom) = menu::span(look.rows, index);
            let middle = (top + bottom) / 2.0 * scale;
            if row.separated {
                self.draw_hairline(
                    parent,
                    look.size.0,
                    menu::separator(look.rows, index),
                    scale,
                )?;
            }
            if let Some(level) = &row.level {
                let (left, right) = menu::track(look.rows, index, look.size.0);
                let (left, right) = (left * scale, right * scale);
                let (line, track) = menu::level_lines(look.rows, index);
                let line = line * scale;
                let label = self.text_image(&[(label, style::TEXT_COLOR)])?;
                self.place(parent, &label, left, line - label.height() as f32 / 2.0)?;
                if let Some(value) = &look.values[index] {
                    let value = self.text_image(&[(value, style::DAY_COLOR)])?;
                    let x = right - value.width() as f32;
                    self.place(parent, &value, x, line - value.height() as f32 / 2.0)?;
                }
                let fraction = f32::from(level.percent) / 100.0;
                self.draw_slider(parent, left, right, track * scale, fraction, scale)?;
                if let Some(button) = menu::button(look.rows, index, look.size.0) {
                    self.draw_mute(parent, button, look.speaker, level.muted, scale)?;
                }
                continue;
            }
            if let Some(reading) = &row.reading {
                let value = look.values[index].as_ref();
                self.draw_reading(parent, look, index, (reading, label, value), scale)?;
                continue;
            }
            if row.checked {
                let check = self.text_image(&[(look.check, style::TEXT_COLOR)])?;
                self.place(
                    parent,
                    &check,
                    marks * scale,
                    middle - check.height() as f32 / 2.0,
                )?;
            }
            let color = if row.command.is_some() {
                style::TEXT_COLOR
            } else {
                style::DAY_COLOR
            };
            let label = self.text_image(&[(label, color)])?;
            self.place(
                parent,
                &label,
                labels * scale,
                middle - label.height() as f32 / 2.0,
            )?;
        }
        Ok(())
    }

    fn draw_reading(
        &self,
        parent: &Layer,
        look: &MenuLook<'_>,
        index: usize,
        (reading, label, value): (&Reading, &Text, Option<&Text>),
        scale: f32,
    ) -> platform::Result<()> {
        let (left, right) = menu::track(look.rows, index, look.size.0);
        let (left, right) = (left * scale, right * scale);
        let line = if let Some(percent) = reading.percent {
            let (line, bar) = menu::level_lines(look.rows, index);
            self.draw_bar(parent, (left, right), bar * scale, percent, scale)?;
            line * scale
        } else {
            let (top, bottom) = menu::span(look.rows, index);
            (top + bottom) / 2.0 * scale
        };
        if let Some(icon) = &reading.icon {
            let edge = (menu::READING_ICON * scale).round();
            let icon = self
                .compositor
                .image_from_pixels(icon, edge as u32, edge as u32)?;
            self.place(parent, &icon, left, line - edge / 2.0)?;
        }
        let label = self.text_image(&[(label, style::TEXT_COLOR)])?;
        let x = menu::reading_label(look.rows, index) * scale;
        self.place(parent, &label, x, line - label.height() as f32 / 2.0)?;
        if let Some(value) = value {
            let value = self.text_image(&[(value, style::DAY_COLOR)])?;
            let x = right - value.width() as f32;
            self.place(parent, &value, x, line - value.height() as f32 / 2.0)?;
        }
        Ok(())
    }

    /// A bar between two ends centred on `y`, filled up to `percent`.
    fn draw_bar(
        &self,
        parent: &Layer,
        (left, right): (f32, f32),
        y: f32,
        percent: u8,
        scale: f32,
    ) -> platform::Result<()> {
        let height = (style::READING_BAR * scale).round().max(2.0);
        let width = (right - left).round();
        let part = f32::from(percent.min(100)) / 100.0;
        let whole = RectF {
            left: 0.0,
            top: 0.0,
            right: width,
            bottom: height,
        };
        let filled = RectF {
            right: (width * part).round(),
            ..whole
        };
        let color = if part * f32::from(style::LOAD_STEPS) >= f32::from(style::LOAD_FULL) {
            style::battery_fill(Supply::Low)
        } else {
            style::VALUE_FILL
        };
        let radius = height / 2.0;
        let mut drawn = Ok(());
        let bar = self
            .compositor
            .create_image(width as u32, height as u32, |canvas| {
                drawn = canvas
                    .fill_round_rect(whole, radius, Paint::Solid(style::TRACK_FILL))
                    .and_then(|()| {
                        canvas.clipped(filled, |canvas| {
                            canvas.fill_round_rect(whole, radius, Paint::Solid(color))
                        })
                    });
            })?;
        drawn?;
        self.place(parent, &bar, left, y - height / 2.0)
    }

    /// Draws the button that turns the sound off, filled while it is off.
    fn draw_mute(
        &self,
        parent: &Layer,
        button: RectF,
        speaker: &Text,
        muted: bool,
        scale: f32,
    ) -> platform::Result<()> {
        let (fill, color) = if muted {
            (style::VALUE_FILL, style::KNOB_ON_FILL)
        } else {
            (style::BUTTON_FILL, style::TEXT_COLOR)
        };
        let (left, top) = ((button.left * scale).round(), (button.top * scale).round());
        let edge = ((button.right - button.left) * scale).round();
        let plate = rounded(
            &self.compositor,
            edge,
            edge,
            style::HIGHLIGHT_RADIUS * scale,
            fill,
        )?;
        self.place(parent, &plate, left, top)?;
        let glyph = self.text_image(&[(speaker, color)])?;
        self.place(
            parent,
            &glyph,
            left + (edge - glyph.width() as f32) / 2.0,
            top + (edge - glyph.height() as f32) / 2.0,
        )
    }

    /// Shows the menu, as `place_overflow` does the hidden icons. Rows are added at its top.
    pub(crate) fn place_menu(&self, look: &Look, to: RectF, scale: f32) -> platform::Result<()> {
        self.menu
            .turn(&self.compositor, look, to, Hold::Bottom, scale)
    }

    /// Draws a card for each window. Returns why a window has no live picture, if one has none:
    /// it shows the app's icon.
    pub(crate) fn set_previews(
        &mut self,
        window: WindowRef,
        look: &PreviewsLook<'_>,
        scale: f32,
    ) -> platform::Result<Option<platform::Error>> {
        self.clear_previews()?;
        let mut missing = None;
        for ((card, title), &id) in look.cards.iter().zip(look.titles).zip(look.windows) {
            if let Err(error) = self.draw_shot(window, id, card, look.icon, scale)? {
                missing = Some(error);
            }
            let parent = &self.previews.content;
            let middle = card.title_middle() * scale;
            if let Some(icon) = look.icon {
                let edge = previews::ICON * scale;
                let pixels = edge.round() as u32;
                let icon = self.compositor.image_from_pixels(icon, pixels, pixels)?;
                self.place(parent, &icon, card.icon_left() * scale, middle - edge / 2.0)?;
            }
            if let Some(title) = title.as_ref().filter(|title| title.width > 0.0) {
                let image = self.text_image(&[(title, style::TEXT_COLOR)])?;
                let y = middle - image.height() as f32 / 2.0;
                self.place(parent, &image, card.title_left() * scale, y)?;
            }
            if let Some(close) = look.close {
                let button = self.draw_close(close, card.close, scale)?;
                self.closes.push(button);
            }
        }
        Ok(missing)
    }

    pub(crate) fn clear_previews(&mut self) -> platform::Result<()> {
        self.closes.clear();
        let cleared = self.previews.content.clear();
        self.pictures.clear();
        cleared
    }

    /// The window's live picture with round corners and a hairline around it.
    fn draw_shot(
        &mut self,
        window: WindowRef,
        id: WindowId,
        card: &Card,
        icon: Option<&Pixels>,
        scale: f32,
    ) -> platform::Result<platform::Result<()>> {
        let rect = card.picture;
        let (left, top) = ((rect.left * scale).round(), (rect.top * scale).round());
        let width = ((rect.right - rect.left) * scale).round().max(1.0);
        let height = ((rect.bottom - rect.top) * scale).round().max(1.0);
        let radius = previews::PICTURE_RADIUS * scale;
        let parent = &self.previews.content;
        let size = (width as u32, height as u32);
        let shown = match LiveLayer::new(&self.compositor, window, id, size) {
            Ok(picture) => {
                let holder = self.compositor.create_layer()?;
                holder.set_transform(Transform::translate(left, top))?;
                let whole = RectF {
                    left: 0.0,
                    top: 0.0,
                    right: width,
                    bottom: height,
                };
                self.compositor.clip_round(&holder, whole, radius)?;
                holder.add(picture.layer())?;
                parent.add(&holder)?;
                self.pictures.push(picture);
                Ok(())
            }
            Err(error) => {
                if let Some(icon) = icon {
                    let edge = (style::PREVIEW_ICON * scale).round() as u32;
                    let icon = self.compositor.image_from_pixels(icon, edge, edge)?;
                    self.place_centered(parent, &icon, left + width / 2.0, top + height / 2.0)?;
                }
                Err(error)
            }
        };
        let mut drawn = Ok(());
        let line = self.compositor.create_image(size.0, size.1, |canvas| {
            let rect = RectF {
                left: 0.5,
                top: 0.5,
                right: width - 0.5,
                bottom: height - 0.5,
            };
            let paint = Paint::Solid(style::PREVIEW_LINE);
            drawn = canvas.stroke_round_rect(rect, radius - 0.5, 1.0, paint);
        })?;
        drawn?;
        self.place(parent, &line, left, top)?;
        Ok(shown)
    }

    fn draw_close(
        &self,
        glyph: &Text,
        rect: RectF,
        scale: f32,
    ) -> platform::Result<(Layer, Layer)> {
        let edge = (previews::CLOSE * scale).round();
        let layer = || self.compositor.create_layer();
        let (button, lit) = (layer()?, layer()?);
        let disc = |color| rounded(&self.compositor, edge, edge, edge / 2.0, color);
        button.set_image(Some(&disc(style::PREVIEW_CLOSE)?))?;
        button.set_transform(Transform::translate(
            (rect.left * scale).round(),
            (rect.top * scale).round(),
        ))?;
        button.set_opacity(0.0)?;
        lit.set_image(Some(&disc(style::PRESSED_FILL)?))?;
        lit.set_opacity(0.0)?;
        button.add(&lit)?;
        let glyph = self.text_image(&[(glyph, style::TEXT_COLOR)])?;
        self.place_centered(&button, &glyph, edge / 2.0, edge / 2.0)?;
        self.previews.content.add(&button)?;
        Ok((button, lit))
    }

    /// Shows the button that closes the window of the card at `on`, lit up when `lit`.
    pub(crate) fn show_close(&self, on: Option<usize>, lit: bool) -> platform::Result<()> {
        let shown = |shown: bool| if shown { 1.0 } else { 0.0 };
        self.closes
            .iter()
            .enumerate()
            .try_for_each(|(index, (button, light))| {
                button.set_opacity(shown(on == Some(index)))?;
                light.set_opacity(shown(lit))
            })
    }

    /// Shows the previews, as `place_overflow` does the hidden icons.
    pub(crate) fn place_previews(
        &self,
        look: &Look,
        to: RectF,
        scale: f32,
    ) -> platform::Result<()> {
        self.previews
            .turn(&self.compositor, look, to, Hold::Top, scale)
    }

    /// Draws the label of an icon that is about to be removed. Returns its size in pixels.
    pub(crate) fn set_badge(
        &mut self,
        glyph: &Text,
        label: &Text,
        scale: f32,
    ) -> platform::Result<(f32, f32)> {
        let glyph = self.text_image(&[(glyph, style::TEXT_COLOR)])?;
        let label = self.text_image(&[(label, style::TEXT_COLOR)])?;
        let width = (glyph.width() + label.width()) as f32 / scale
            + 2.0 * style::BADGE_PADDING
            + style::BADGE_SPACE;
        let size = (width, style::BADGE_HEIGHT);
        self.badge.resize(&self.compositor, size, scale)?;
        self.badge.content.clear()?;
        let left = style::BADGE_PADDING * scale;
        let middle = style::BADGE_HEIGHT * scale / 2.0;
        for (image, x) in [
            (&glyph, left),
            (
                &label,
                left + glyph.width() as f32 + style::BADGE_SPACE * scale,
            ),
        ] {
            let y = middle - image.height() as f32 / 2.0;
            self.place(&self.badge.content, image, x, y)?;
        }
        Ok(((size.0 * scale).round(), (size.1 * scale).round()))
    }

    pub(crate) fn place_badge(
        &self,
        left: f32,
        top: f32,
        open: f32,
        scale: f32,
    ) -> platform::Result<()> {
        self.badge.place(left, top, open, scale)
    }

    /// Draws the label over what the pointer is on, a line under the other. Returns its size
    /// in pixels.
    pub(crate) fn set_tip(&mut self, lines: &[Text], scale: f32) -> platform::Result<(f32, f32)> {
        let lines: Vec<(&Text, Color)> =
            lines.iter().map(|line| (line, style::TEXT_COLOR)).collect();
        let text = self.text_image(&lines)?;
        let (side, above) = style::TIP_PADDING;
        let size = (
            text.width() as f32 / scale + 2.0 * side,
            text.height() as f32 / scale + 2.0 * above,
        );
        self.tip.resize(&self.compositor, size, scale)?;
        self.tip.content.clear()?;
        self.place(&self.tip.content, &text, side * scale, above * scale)?;
        Ok(((size.0 * scale).round(), (size.1 * scale).round()))
    }

    pub(crate) fn place_tip(
        &self,
        left: f32,
        top: f32,
        open: f32,
        scale: f32,
    ) -> platform::Result<()> {
        self.tip.place(left, top, open, scale)
    }

    /// A hairline at height `y` across a popup `width` wide, in DIPs.
    fn draw_hairline(
        &self,
        parent: &Layer,
        width: f32,
        y: f32,
        scale: f32,
    ) -> platform::Result<()> {
        let line = rounded(
            &self.compositor,
            ((width - 2.0 * style::OVERFLOW_PADDING) * scale).round(),
            1.0,
            0.0,
            style::HOVER_FILL,
        )?;
        self.place(parent, &line, style::OVERFLOW_PADDING * scale, y * scale)
    }

    /// Shows `pixels` as the dragged icon, `size` pixels square, or hides it.
    pub(crate) fn set_ghost(&mut self, pixels: Option<&Pixels>, size: f32) -> platform::Result<()> {
        let Some(pixels) = pixels else {
            self.ghost_size = 0.0;
            self.ghost.set_image(None)?;
            return self.ghost.set_opacity(0.0);
        };
        let edge = size.round().max(1.0) as u32;
        let image = self.compositor.image_from_pixels(pixels, edge, edge)?;
        self.ghost.set_image(Some(&image))?;
        self.ghost_size = edge as f32;
        self.ghost.set_opacity(1.0)
    }

    /// Centers the dragged icon on a client point.
    pub(crate) fn move_ghost(&self, x: f32, y: f32) -> platform::Result<()> {
        let half = self.ghost_size / 2.0;
        self.ghost
            .set_transform(Transform::translate((x - half).round(), (y - half).round()))
    }

    /// Centers the dragged icon on a client point at another size than it was drawn at.
    pub(crate) fn place_ghost(
        &self,
        x: f32,
        y: f32,
        size: f32,
        opacity: f32,
    ) -> platform::Result<()> {
        if self.ghost_size <= 0.0 {
            return Ok(());
        }
        let scale = size / self.ghost_size;
        self.ghost.set_transform(Transform {
            scale_x: scale,
            scale_y: scale,
            x: x - size / 2.0,
            y: y - size / 2.0,
        })?;
        self.ghost.set_opacity(opacity.clamp(0.0, 1.0))
    }

    /// When the next frame shows, and how long one lasts.
    pub(crate) fn next_frame(&self) -> platform::Result<(Duration, Duration)> {
        self.compositor.next_frame()
    }

    pub(crate) fn commit(&self) -> platform::Result<()> {
        self.compositor.commit()
    }

    pub(crate) fn is_lost(&self) -> bool {
        self.compositor.is_lost()
    }
}

/// Where the parts of the battery are, in pixels.
struct BatteryShape {
    /// Between the number and the case.
    space: f32,
    height: f32,
    line: f32,
    radius: f32,
    /// How far the charge is from the case's outer edge.
    inset: f32,
    case: RectF,
    cap: RectF,
}

impl BatteryShape {
    fn new(look: &BatteryLook, scale: f32) -> Self {
        let px = |dips: f32| (dips * scale).round();
        let (width, case_height) = (px(style::BATTERY.0), px(style::BATTERY.1));
        let (cap_width, cap_height) = (px(style::BATTERY_CAP.0), px(style::BATTERY_CAP.1));
        let line = px(style::BATTERY_LINE).max(1.0);
        let height = look
            .percent
            .as_ref()
            .map_or(0.0, |percent| percent.height.ceil())
            .max(case_height);
        let left = look.percent_width.ceil();
        let top = ((height - case_height) / 2.0).round();
        let cap_top = top + ((case_height - cap_height) / 2.0).round();
        let right = left + width;
        Self {
            space: px(style::BATTERY_SPACE),
            height,
            line,
            radius: style::BATTERY_RADIUS * scale,
            inset: line + px(style::BATTERY_INSET) - 1.0,
            case: RectF {
                left,
                top,
                right,
                bottom: top + case_height,
            },
            // Reaches under the case's edge, so only its outer end shows as round.
            cap: RectF {
                left: right - cap_width,
                top: cap_top,
                right: right + cap_width,
                bottom: cap_top + cap_height,
            },
        }
    }

    /// The case, smaller by `inset` on every side.
    fn within(&self, inset: f32) -> RectF {
        RectF {
            left: self.case.left + inset,
            top: self.case.top + inset,
            right: self.case.right - inset,
            bottom: self.case.bottom - inset,
        }
    }

    /// The whole height between two edges.
    fn strip(&self, left: f32, right: f32) -> RectF {
        RectF {
            left,
            top: 0.0,
            right,
            bottom: self.height,
        }
    }

    /// The sign in the case reads on both sides of the charge's edge: dark over the charge,
    /// light over the empty part.
    fn draw(&self, canvas: &mut Canvas<'_>, look: &BatteryLook) -> platform::Result<()> {
        let centered = |text: &Text| ((self.height - text.height) / 2.0).round();
        if let Some(percent) = &look.percent {
            let space = look.percent_width - self.space - percent.width;
            canvas.draw_text(percent, space.round(), centered(percent), style::TEXT_COLOR)?;
        }
        let case = Paint::Solid(style::BATTERY_CASE);
        let half = self.line / 2.0;
        canvas.stroke_round_rect(self.within(half), self.radius - half, self.line, case)?;
        canvas.clipped(self.strip(self.case.right, self.cap.right), |canvas| {
            canvas.fill_round_rect(self.cap, self.cap.right - self.case.right, case)
        })?;
        let sign = |canvas: &mut Canvas<'_>, ink| match &look.sign {
            Some(sign) => {
                let x = (self.case.left + self.case.right - sign.width) / 2.0;
                canvas.draw_text(sign, x.round(), centered(sign), ink)
            }
            None => Ok(()),
        };
        let inside = self.within(self.inset);
        let edge = (inside.left + (inside.right - inside.left) * look.charge).round();
        canvas.clipped(self.strip(0.0, edge), |canvas| {
            let radius = (self.radius - self.inset).max(1.0);
            canvas.fill_round_rect(inside, radius, Paint::Solid(look.fill))?;
            sign(canvas, style::BATTERY_INK)
        })?;
        canvas.clipped(self.strip(edge, self.case.right), |canvas| {
            sign(canvas, style::TEXT_COLOR)
        })
    }
}

impl Popup {
    /// An empty one, not shown, above what the root holds.
    fn new(compositor: &Compositor) -> platform::Result<Self> {
        let popup = Self {
            root: compositor.create_layer()?,
            background: compositor.create_layer()?,
            inside: compositor.create_layer()?,
            highlight: compositor.create_layer()?,
            content: compositor.create_layer()?,
            drawn: Cell::new((0, 0)),
        };
        popup.root.set_opacity(0.0)?;
        popup.root.add(&popup.background)?;
        popup.inside.add(&popup.highlight)?;
        popup.inside.add(&popup.content)?;
        popup.root.add(&popup.inside)?;
        compositor.root().add(&popup.root)?;
        Ok(popup)
    }

    /// Draws the background for a size in DIPs, unless it has that size.
    fn resize(
        &self,
        compositor: &Compositor,
        (width, height): (f32, f32),
        scale: f32,
    ) -> platform::Result<()> {
        self.draw_back(compositor, (width * scale, height * scale), scale)
    }

    fn draw_back(
        &self,
        compositor: &Compositor,
        (width, height): (f32, f32),
        scale: f32,
    ) -> platform::Result<()> {
        let size = (width.round() as u32, height.round() as u32);
        if size != self.drawn.get() {
            let image = draw_background(
                compositor,
                size.0 as f32,
                size.1 as f32,
                style::OVERFLOW_RADIUS * scale,
                style::POPUP_FILL,
            )?;
            self.background.set_image(Some(&image))?;
            self.drawn.set(size);
        }
        Ok(())
    }

    /// Places the top-left corner at (`left`, `top`), `open` from 0 (closed, invisible) to 1.
    fn place(&self, left: f32, top: f32, open: f32, scale: f32) -> platform::Result<()> {
        let (width, height) = self.drawn.get();
        let (left, top) = (left.round(), top.round());
        let rect = RectF {
            left,
            top,
            right: left + width as f32,
            bottom: top + height as f32,
        };
        let open = open.clamp(0.0, 1.0);
        self.root
            .set_transform(unfold::transform(rect, open, scale))?;
        self.root.set_opacity(unfold::opacity(open))
    }

    /// Shows it as `look` says on its way to `to`, for which its content is laid out.
    fn turn(
        &self,
        compositor: &Compositor,
        look: &Look,
        to: RectF,
        hold: Hold,
        scale: f32,
    ) -> platform::Result<()> {
        if look.open == 0.0 {
            return self.root.set_opacity(0.0);
        }
        let rect = look.rect;
        let size = (rect.right - rect.left, rect.bottom - rect.top);
        self.draw_back(compositor, size, scale)?;
        self.place(rect.left, rect.top, look.open, scale)?;
        let down = match hold {
            Hold::Top => 0.0,
            Hold::Bottom => to.top - rect.top,
        };
        // The middle of the content stays in the middle of the panel.
        let across = (size.0 - (to.right - to.left)) / 2.0;
        self.inside
            .set_transform(Transform::translate(across.round(), down))?;
        self.inside.set_opacity(look.content)?;
        self.root.set_clip((rect != to).then_some(RectF {
            left: 0.0,
            top: 0.0,
            right: size.0,
            bottom: size.1,
        }))
    }
}

/// A rounded background in three layers, the left cap, the middle column and the right cap, so
/// its width changes without drawing it again.
struct Background {
    layers: [Layer; 3],
    /// The width of the image and of each cap in it, in pixels.
    width: f32,
    cap: f32,
}

impl Background {
    fn new(compositor: &Compositor) -> platform::Result<Self> {
        let layers = [
            compositor.create_layer()?,
            compositor.create_layer()?,
            compositor.create_layer()?,
        ];
        for layer in &layers {
            layer.set_hard_edges()?;
            compositor.root().add(layer)?;
        }
        Ok(Self {
            layers,
            width: 0.0,
            cap: 0.0,
        })
    }

    /// Draws it `height` pixels tall with corners of `radius`.
    fn draw(&mut self, compositor: &Compositor, height: f32, radius: f32) -> platform::Result<()> {
        let cap = radius + 1.0;
        let width = 2.0 * cap + 1.0;
        let image = draw_background(compositor, width, height, radius, style::FILL)?;
        let clips = [(0.0, cap), (cap, cap + 1.0), (cap + 1.0, width)];
        for (layer, (left, right)) in self.layers.iter().zip(clips) {
            layer.set_image(Some(&image))?;
            layer.set_clip(Some(RectF {
                left,
                top: 0.0,
                right,
                bottom: height,
            }))?;
        }
        self.width = width;
        self.cap = cap;
        Ok(())
    }

    /// Spans it from `left` to `right` at `top`.
    fn place(&self, left: f32, right: f32, top: f32) -> platform::Result<()> {
        let middle = (right - left - 2.0 * self.cap).max(0.0);
        let [left_cap, stretch, right_cap] = &self.layers;
        left_cap.set_transform(Transform::translate(left, top))?;
        // The image column at `cap` lands at `left + cap` and spans `middle` pixels.
        stretch.set_transform(Transform {
            scale_x: middle,
            scale_y: 1.0,
            x: left + self.cap - self.cap * middle,
            y: top,
        })?;
        right_cap.set_transform(Transform::translate(right - self.width, top))
    }
}
