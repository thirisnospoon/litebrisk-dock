//! The panel Win+Space and Alt+Shift show (ADR 0019): the keyboard layouts in a row, with a frame that slides
//! to the one turned to. Its window exists only while it is open.

use std::rc::Rc;
use std::time::{Duration, Instant};

use domain::clock::FrameClock;
use domain::spring::Spring;
use platform::RectPx;
use platform::compose::{Compositor, Layer, Transform};
use platform::input::{self, KeyboardLayout};
use platform::monitor::Monitor;
use platform::taken_keys;
use platform::text::{Font, Fonts};
use platform::window::{Event, Handler, Options, Window, WindowRef};
use store::Log;

use super::draw::{Frame, LARGE_FILL, draw_background};
use super::style;
use crate::product;

const OPEN_SETTLE: Duration = Duration::from_millis(280);
const LEAVE_SETTLE: Duration = Duration::from_millis(180);
const SLIDE_SETTLE: Duration = Duration::from_millis(280);
/// How long the panel stays after the last turn once the keys are let go.
const LINGER: Duration = Duration::from_millis(350);
/// How much smaller the panel is when it begins to open.
const OPEN_SCALE: f32 = 0.06;
const PADDING: f32 = 10.0;
const TILE: (f32, f32) = (112.0, 84.0);
const RADIUS: f32 = 16.0;
const FRAME_RADIUS: f32 = 10.0;
const CODE_SIZE: f32 = 26.0;
const CODE_WEIGHT: u16 = 600;
const NAME_SIZE: f32 = 12.0;
/// The middle of the two lines, from a tile's top edge.
const CODE_LINE: f32 = 34.0;
const NAME_LINE: f32 = 64.0;
const NAME_INSET: f32 = 8.0;
/// Of the layouts that are not selected.
const FAINT: f32 = 0.55;
/// The part of the monitor's width the panel may take.
const MOST_WIDTH: f32 = 0.9;

/// Looks whether the key is still held.
const CHECK_TIMER: usize = 1;
const CHECK_EVERY: Duration = Duration::from_millis(50);

/// What can be turned to.
pub(super) struct Choice {
    pub(super) monitor: Monitor,
    pub(super) layouts: Vec<KeyboardLayout>,
    /// The one in use.
    pub(super) current: KeyboardLayout,
}

pub(super) struct LayoutPanel {
    window: Option<Window<View>>,
    log: Rc<Log>,
}

impl LayoutPanel {
    pub(super) fn new(log: Rc<Log>) -> Self {
        Self { window: None, log }
    }

    /// Shows the turn to the next layout, or the one before, and returns which that is.
    pub(super) fn turn(&mut self, choice: Choice, forward: bool) -> Option<KeyboardLayout> {
        // A turn may come before the last one has been carried out.
        let shown = self.window.as_ref().and_then(|window| {
            window
                .with(|view, _| view.selected_among(&choice.layouts))
                .flatten()
        });
        let from = shown.unwrap_or(choice.current);
        let to = input::next(&choice.layouts, from, forward)?;
        if shown.is_none() {
            self.window = None;
            self.open(choice);
        }
        if let Some(window) = &self.window {
            window.with(|view, _| view.turn_to(to));
        }
        Some(to)
    }

    fn open(&mut self, choice: Choice) {
        let options = Options {
            class: product::LAYOUTS_CLASS,
            title: product::LAYOUTS_TITLE,
            topmost: true,
            tool: true,
            no_activate: true,
            composited: true,
            click_through: false,
        };
        let log = Rc::clone(&self.log);
        match Window::create(options, |window| View::new(window, choice, log)) {
            Ok(window) => {
                window.with(View::start);
                self.window = Some(window);
            }
            Err(error) => self.log.error(format_args!("layouts: {error}")),
        }
    }

    /// Makes one frame if anything changed, and destroys the window once it has closed.
    /// Returns whether it drew.
    pub(super) fn frame(&mut self) -> bool {
        let Some((drew, closed)) = self
            .window
            .as_ref()
            .and_then(|window| window.with(|view, _| (view.frame(), view.is_closed())))
        else {
            return false;
        };
        if closed {
            self.window = None;
        }
        drew
    }
}

struct View {
    compositor: Compositor,
    fonts: Fonts,
    log: Rc<Log>,
    monitor: Monitor,
    scale: f32,
    layouts: Vec<KeyboardLayout>,
    names: Vec<(String, String)>,
    selected: usize,
    /// Which layouts have room: from this one on, this many.
    first: usize,
    room: usize,

    panel: Layer,
    back: Layer,
    frame: Frame,
    /// Holds the tiles.
    row: Layer,
    tiles: Vec<Layer>,

    /// The tile the frame is at, counted from the first shown.
    place: Spring,
    opening: Spring,
    turned: Instant,
    clock: FrameClock,
    dirty: bool,
    lost: bool,
}

impl View {
    fn new(window: WindowRef, choice: Choice, log: Rc<Log>) -> platform::Result<Self> {
        let compositor = Compositor::new(window)?;
        let Choice {
            monitor,
            layouts,
            current,
        } = choice;
        let scale = monitor.scale();
        let layer = || compositor.create_layer();
        let width = monitor.bounds.width() as f32 / scale * MOST_WIDTH;
        let mut view = Self {
            fonts: Fonts::new()?,
            panel: layer()?,
            back: layer()?,
            frame: Frame::new(&compositor)?,
            row: layer()?,
            tiles: Vec::new(),
            names: names(&layouts),
            selected: layouts.iter().position(|&l| l == current).unwrap_or(0),
            first: 0,
            room: room_for(layouts.len(), width),
            layouts,
            scale,
            monitor,
            place: Spring::new(0.0, SLIDE_SETTLE),
            opening: Spring::new(0.0, OPEN_SETTLE),
            turned: Instant::now(),
            clock: FrameClock::default(),
            dirty: true,
            lost: false,
            compositor,
            log,
        };
        view.compositor.root().add(&view.panel)?;
        for layer in [&view.back, view.frame.layer(), &view.row] {
            view.panel.add(layer)?;
        }
        let (width, height) = view.size();
        view.back.set_image(Some(&draw_background(
            &view.compositor,
            width,
            height,
            RADIUS * scale,
            LARGE_FILL,
        )?))?;
        view.frame
            .draw(&view.compositor, TILE.1 * scale, FRAME_RADIUS * scale)?;
        view.first = first_shown(view.selected, 0, view.room);
        view.place = Spring::new((view.selected - view.first) as f32, SLIDE_SETTLE);
        view.draw_tiles()?;
        Ok(view)
    }

    fn start(&mut self, window: WindowRef) {
        self.opening.set_target(1.0);
        let bounds = self.monitor.bounds;
        let (width, height) = self.size();
        let left = bounds.left + (bounds.width() - width as i32) / 2;
        let top = bounds.top + (bounds.height() - height as i32) / 2;
        let placed = window.set_bounds(RectPx {
            left,
            top,
            right: left + width as i32,
            bottom: top + height as i32,
        });
        self.checked(placed);
        self.frame();
        self.clock.reset();
        window.set_visible(true);
        window.set_timer(CHECK_TIMER, CHECK_EVERY);
    }

    /// The layout turned to last, when these are still the ones shown and the panel is not
    /// closing.
    fn selected_among(&self, layouts: &[KeyboardLayout]) -> Option<KeyboardLayout> {
        let open = !self.lost && self.opening.target() > 0.0;
        (open && self.layouts == layouts)
            .then(|| self.layouts.get(self.selected).copied())
            .flatten()
    }

    fn turn_to(&mut self, layout: KeyboardLayout) {
        self.turned = Instant::now();
        let Some(index) = self.layouts.iter().position(|&l| l == layout) else {
            return;
        };
        self.selected = index;
        let first = first_shown(index, self.first, self.room);
        if first != self.first {
            self.first = first;
            let drawn = self.draw_tiles();
            self.checked(drawn);
        }
        self.place.set_target((index - first) as f32);
        self.dirty = true;
    }

    fn is_closed(&self) -> bool {
        self.lost || (self.opening.target() == 0.0 && self.opening.is_settled() && !self.dirty)
    }

    fn leave(&mut self) {
        self.opening.retime(LEAVE_SETTLE);
        self.opening.set_target(0.0);
        self.dirty = true;
    }

    fn checked(&mut self, result: platform::Result<()>) {
        if let Err(error) = result {
            self.log.warn(format_args!("layouts: {error}"));
            self.lost |= error.is_device_lost() || self.compositor.is_lost();
        }
    }

    /// In pixels.
    fn size(&self) -> (f32, f32) {
        let width = self.room as f32 * TILE.0 + 2.0 * PADDING;
        let height = TILE.1 + 2.0 * PADDING;
        ((width * self.scale).ceil(), (height * self.scale).ceil())
    }

    /// The left edge of a tile, counted from the first shown, in pixels.
    fn left_of(&self, place: f32) -> f32 {
        (PADDING + place * TILE.0) * self.scale
    }

    fn draw_tiles(&mut self) -> platform::Result<()> {
        self.row.clear()?;
        self.tiles.clear();
        let shown = self.names.iter().skip(self.first).take(self.room);
        for (place, (code, name)) in shown.enumerate() {
            let tile = self.draw_tile(code, name)?;
            tile.set_transform(Transform::translate(
                self.left_of(place as f32).round(),
                (PADDING * self.scale).round(),
            ))?;
            self.row.add(&tile)?;
            self.tiles.push(tile);
        }
        Ok(())
    }

    fn draw_tile(&self, code: &str, name: &str) -> platform::Result<Layer> {
        let (width, height) = (TILE.0 * self.scale, TILE.1 * self.scale);
        let font = |size: f32, weight| Font {
            family: style::TEXT_FONT,
            size: size * self.scale,
            weight,
        };
        let room = width - 2.0 * NAME_INSET * self.scale;
        let lines = [
            (code, font(CODE_SIZE, CODE_WEIGHT), CODE_LINE),
            (name, font(NAME_SIZE, 400), NAME_LINE),
        ];
        let mut texts = Vec::with_capacity(lines.len());
        for (text, font, line) in lines {
            texts.push((self.fonts.layout_within(text, font, room)?, line));
        }
        let mut drawn = Ok(());
        let image = self
            .compositor
            .create_image(width as u32, height as u32, |canvas| {
                drawn = texts.iter().try_for_each(|(text, line)| {
                    let x = ((width - text.width) / 2.0).round();
                    let y = (line * self.scale - text.height / 2.0).round();
                    canvas.draw_text(text, x, y, style::TEXT_COLOR)
                });
            })?;
        drawn?;
        let layer = self.compositor.create_layer()?;
        layer.set_image(Some(&image))?;
        Ok(layer)
    }

    fn frame(&mut self) -> bool {
        let settled = self.opening.is_settled() && self.place.is_settled();
        if self.lost || (!self.dirty && settled) {
            self.clock.reset();
            return false;
        }
        let step = match self.compositor.next_frame() {
            Ok((next, period)) => self.clock.step(next, period),
            Err(error) => {
                self.checked(Err(error));
                Duration::ZERO
            }
        };
        self.dirty = false;
        self.opening.step(step);
        self.place.step(step);
        let drawn = self.draw();
        self.checked(drawn);
        true
    }

    fn draw(&self) -> platform::Result<()> {
        let open = self.opening.value().clamp(0.0, 1.0);
        let scale = 1.0 - OPEN_SCALE * (1.0 - open);
        let (width, height) = self.size();
        self.panel.set_transform(Transform {
            scale_x: scale,
            scale_y: scale,
            x: width * (1.0 - scale) / 2.0,
            y: height * (1.0 - scale) / 2.0,
        })?;
        self.panel.set_opacity(open)?;
        let place = self.place.value();
        self.frame.place(
            self.left_of(place).round(),
            self.left_of(place + 1.0).round(),
            (PADDING * self.scale).round(),
        )?;
        for (index, tile) in self.tiles.iter().enumerate() {
            let near = 1.0 - (place - index as f32).abs().min(1.0);
            tile.set_opacity(FAINT + (1.0 - FAINT) * near)?;
        }
        self.compositor.commit()
    }
}

impl Handler for View {
    fn event(&mut self, _window: WindowRef, event: Event) {
        let leaves = match event {
            Event::Timer(CHECK_TIMER) => {
                !taken_keys::layout_key_held() && self.turned.elapsed() >= LINGER
            }
            Event::DisplayChanged | Event::CloseRequested | Event::SessionEnding => true,
            _ => false,
        };
        if leaves && self.opening.target() > 0.0 {
            self.leave();
        }
    }
}

/// How many of `count` tiles fit in `width`; at least one.
fn room_for(count: usize, width: f32) -> usize {
    let most = ((width - 2.0 * PADDING) / TILE.0).floor().max(1.0);
    count.clamp(1, most as usize)
}

/// The first tile to show, so that `selected` is among `room`, moving no further than needed.
fn first_shown(selected: usize, first: usize, room: usize) -> usize {
    first.clamp((selected + 1).saturating_sub(room), selected)
}

/// Each layout's code, and its language by its own name. Languages used twice, as English of
/// two countries, are named in full.
fn names(layouts: &[KeyboardLayout]) -> Vec<(String, String)> {
    let short: Vec<Option<String>> = layouts.iter().map(|l| l.native_name()).collect();
    layouts
        .iter()
        .zip(&short)
        .map(|(layout, name)| {
            let unique = short.iter().filter(|other| *other == name).count() == 1;
            let full = || layout.display_name();
            let name = name.clone().filter(|_| unique).or_else(full);
            (
                layout.short_name().unwrap_or_else(|| "?".to_owned()),
                capitalized(&name.unwrap_or_default()),
            )
        })
        .collect()
}

/// Many languages write their names small.
fn capitalized(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selected_layout_is_always_shown() {
        assert_eq!(first_shown(1, 0, 3), 0);
        assert_eq!(first_shown(3, 0, 3), 1);
        assert_eq!(first_shown(2, 1, 3), 1);
        // Around the end, back to the start.
        assert_eq!(first_shown(0, 4, 3), 0);
        for selected in 0..9 {
            for first in 0..9 {
                let shown = first_shown(selected, first, 4);
                assert!((shown..shown + 4).contains(&selected));
            }
        }
    }

    #[test]
    fn a_narrow_screen_has_room_for_one() {
        assert_eq!(room_for(3, 1700.0), 3);
        assert_eq!(room_for(64, 1700.0), 15);
        assert_eq!(room_for(3, 50.0), 1);
    }

    #[test]
    fn names_begin_large() {
        assert_eq!(capitalized("русский"), "Русский");
        assert_eq!(capitalized(""), "");
        let installed = input::installed().unwrap();
        for (code, name) in names(&installed) {
            assert!(!code.is_empty() && !name.is_empty());
        }
    }
}
