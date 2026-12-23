//! The visual tree: the row's background in three slices and one layer per icon, then the
//! notification area with a background of its own.
//!
//! Bitmaps are drawn once per device and scale; a frame only moves layers (ADR 0001). The
//! scene holds nothing the dock cannot rebuild, so after a lost device it is dropped and made
//! again.

use domain::magnify::Layout;
use platform::compose::{Canvas, Color, Compositor, Image, Layer, Paint, RectF, Transform};
use platform::shell::Pixels;
use platform::taskband::{Marks, ProgressState};
use platform::text::Text;
use platform::window::WindowRef;

use super::draw::{draw_background, rounded};
use super::geometry::Geometry;
use super::menu::{self, Row};
use super::options::{self, Control};
use super::panel::{Grid, Part, Slot};
use super::previews::Card;
use super::style;

pub(crate) struct Scene {
    compositor: Compositor,
    /// Left cap, stretched middle, right cap. The background is a short image whose one-pixel
    /// middle column is stretched, so it can take any width without being redrawn.
    background: Background,
    panel: PanelLayers,
    overflow: Popup,
    menu: Popup,
    /// The windows of the app under the pointer. The compositor draws their pictures above
    /// everything here.
    previews: Popup,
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
    highlight: Layer,
    content: Layer,
    /// The size the background was drawn at, in pixels.
    drawn: (u32, u32),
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

impl OverflowLook<'_> {
    /// The size, in DIPs.
    pub(crate) fn size(&self) -> (f32, f32) {
        match self {
            Self::Icons { grid, .. } => (grid.width, grid.height),
            Self::Settings { .. } => (options::WIDTH, options::height()),
        }
    }
}

/// One setting as shown.
pub(crate) struct OptionLook<'a> {
    pub(crate) control: Control,
    pub(crate) label: &'a Text,
    pub(crate) state: OptionState<'a>,
    /// Whether it applies now; one that does not is dimmed and takes no input.
    pub(crate) enabled: bool,
}

pub(crate) enum OptionState<'a> {
    /// How far along the track, from 0 to 1, and the value as text.
    Slider(f32, &'a Text),
    Toggle(bool),
}

/// What a menu shows.
pub(crate) struct MenuLook<'a> {
    /// In DIPs.
    pub(crate) size: (f32, f32),
    pub(crate) rows: &'a [Row],
    /// Each row's label.
    pub(crate) labels: &'a [Text],
    /// Each level's value.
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
    marks: Marks,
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
            previews,
            badge,
            tip,
            ghost,
            ghost_size: 0.0,
            items,
            tiles: Vec::new(),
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
        for tile in &self.tiles {
            tile.dot.set_image(Some(self.mark(tile.attention)))?;
        }
        Ok(())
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
    fn draw_marks(&self, tile: &Tile) -> platform::Result<()> {
        tile.over.clear()?;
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
        if let Some(badge) = &tile.marks.badge {
            let size = (tile.edge * style::APP_BADGE).round() as u32;
            let image = self
                .compositor
                .image_from_pixels(&badge.pixels(size)?, size, size)?;
            self.place(&tile.over, &image, tile.edge - size as f32, 0.0)?;
        }
        Ok(())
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
        self.overflow.resize(&self.compositor, look.size(), scale)?;
        self.overflow.content.clear()?;
        match look {
            OverflowLook::Icons {
                grid,
                tray,
                hint,
                gear,
                footer,
            } => self.draw_icons(grid, tray, hint, gear, footer, scale),
            OverflowLook::Settings { back, title, rows } => {
                self.draw_settings(back, title, rows, scale)
            }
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
        &self,
        back: &Text,
        title: &Text,
        rows: &[OptionLook<'_>],
        scale: f32,
    ) -> platform::Result<()> {
        let parent = &self.overflow.content;
        let (left, right) = options::content();
        let (left, right) = (left * scale, right * scale);
        let (top, bottom) = Control::Back.span();
        let middle = (top + bottom) / 2.0 * scale;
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
            let (top, bottom) = row.control.span();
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
                OptionState::Toggle(on) => {
                    let middle = (top + bottom) / 2.0 * scale;
                    self.place(&layer, &label, left, middle - label.height() as f32 / 2.0)?;
                    let width = (options::TOGGLE_WIDTH * scale).round();
                    let height = (options::TOGGLE_HEIGHT * scale).round();
                    self.draw_toggle(
                        &layer,
                        right - width,
                        middle - height / 2.0,
                        width,
                        height,
                        on,
                    )?;
                }
            }
        }
        Ok(())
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

    /// A switch `width` by `height` at (`left`, `top`); the knob is right and the track
    /// light while it is on, so the state does not rest on colour alone.
    fn draw_toggle(
        &self,
        parent: &Layer,
        left: f32,
        top: f32,
        width: f32,
        height: f32,
        on: bool,
    ) -> platform::Result<()> {
        let (track, knob_fill) = if on {
            (style::VALUE_FILL, style::KNOB_ON_FILL)
        } else {
            (style::TRACK_FILL, style::KNOB_FILL)
        };
        let pill = rounded(&self.compositor, width, height, height / 2.0, track)?;
        self.place(parent, &pill, left, top)?;
        let inset = (3.0 * height / options::TOGGLE_HEIGHT).round();
        let knob = height - 2.0 * inset;
        let knob_image = rounded(&self.compositor, knob, knob, knob / 2.0, knob_fill)?;
        let x = if on {
            left + width - inset - knob
        } else {
            left + inset
        };
        self.place(parent, &knob_image, x, top + inset)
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

    /// Places the hidden icons with their top-left corner at (`left`, `top`), `open` from 0
    /// (closed, invisible) to 1: they fade in and rise into place.
    pub(crate) fn place_overflow(
        &self,
        left: f32,
        top: f32,
        open: f32,
        scale: f32,
    ) -> platform::Result<()> {
        self.overflow.place(left, top, open, scale)
    }

    /// Draws a menu's rows, and its background when its size changed.
    pub(crate) fn set_menu(&mut self, look: &MenuLook<'_>, scale: f32) -> platform::Result<()> {
        self.menu.resize(&self.compositor, look.size, scale)?;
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

    /// Places the menu, as `place_overflow` does the hidden icons.
    pub(crate) fn place_menu(
        &self,
        left: f32,
        top: f32,
        open: f32,
        scale: f32,
    ) -> platform::Result<()> {
        self.menu.place(left, top, open, scale)
    }

    /// Draws the frame around the windows' pictures: a title and a close sign for each card.
    pub(crate) fn set_previews(
        &mut self,
        size: (f32, f32),
        cards: &[Card],
        titles: &[Option<Text>],
        close: Option<&Text>,
        scale: f32,
    ) -> platform::Result<()> {
        self.previews.resize(&self.compositor, size, scale)?;
        self.previews.content.clear()?;
        let parent = &self.previews.content;
        for (card, title) in cards.iter().zip(titles) {
            let middle = card.title_middle() * scale;
            if let Some(title) = title.as_ref().filter(|title| title.width > 0.0) {
                let image = self.text_image(&[(title, style::TEXT_COLOR)])?;
                let y = middle - image.height() as f32 / 2.0;
                self.place(parent, &image, card.title_left() * scale, y)?;
            }
            if let Some(close) = close {
                let image = self.text_image(&[(close, style::TEXT_COLOR)])?;
                let center = (card.close.left + card.close.right) / 2.0 * scale;
                let left = center - image.width() as f32 / 2.0;
                self.place(parent, &image, left, middle - image.height() as f32 / 2.0)?;
            }
        }
        Ok(())
    }

    pub(crate) fn place_previews(
        &self,
        left: f32,
        top: f32,
        open: f32,
        scale: f32,
    ) -> platform::Result<()> {
        self.previews.place(left, top, open, scale)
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
            highlight: compositor.create_layer()?,
            content: compositor.create_layer()?,
            drawn: (0, 0),
        };
        popup.root.set_opacity(0.0)?;
        popup.root.add(&popup.background)?;
        popup.root.add(&popup.highlight)?;
        popup.root.add(&popup.content)?;
        compositor.root().add(&popup.root)?;
        Ok(popup)
    }

    /// Draws the background for a size in DIPs, unless it has that size.
    fn resize(
        &mut self,
        compositor: &Compositor,
        (width, height): (f32, f32),
        scale: f32,
    ) -> platform::Result<()> {
        let size = (
            (width * scale).round() as u32,
            (height * scale).round() as u32,
        );
        if size != self.drawn {
            let image = draw_background(
                compositor,
                size.0 as f32,
                size.1 as f32,
                style::OVERFLOW_RADIUS * scale,
                style::POPUP_FILL,
            )?;
            self.background.set_image(Some(&image))?;
            self.drawn = size;
        }
        Ok(())
    }

    /// Places the top-left corner at (`left`, `top`), `open` from 0 (closed, invisible) to 1:
    /// it fades in and rises into place.
    fn place(&self, left: f32, top: f32, open: f32, scale: f32) -> platform::Result<()> {
        let rise = ((1.0 - open) * style::OVERFLOW_RISE * scale).round();
        self.root
            .set_transform(Transform::translate(left.round(), top.round() + rise))?;
        self.root.set_opacity(open.clamp(0.0, 1.0))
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
