//! The switcher's window: the panel with the pictures, the frame that slides to the selected
//! one, and the picture that grows into the window chosen.

use std::rc::Rc;
use std::time::{Duration, Instant};

use domain::clock::FrameClock;
use domain::spring::Spring;
use domain::switching::Command;
use platform::apps::{self, WindowId};
use platform::compose::{Color, Compositor, Layer, Paint, RectF, Transform};
use platform::monitor::Monitor;
use platform::shell::Pixels;
use platform::switch_keys;
use platform::text::{Font, Fonts};
use platform::thumbnail::Thumbnail;
use platform::window::{Button, Event, Handler, WindowRef};
use platform::{PointPx, RectPx};
use store::Log;

use super::layout::{self, Layout};
use super::{Candidate, Opening, turn_to};
use crate::dock::draw::{draw_background, rounded};
use crate::dock::style;

const OPEN_SETTLE: Duration = Duration::from_millis(150);
const LEAVE_SETTLE: Duration = Duration::from_millis(150);
/// The picture growing into its window.
const GROW_SETTLE: Duration = Duration::from_millis(220);
const SLIDE_SETTLE: Duration = Duration::from_millis(180);
/// How much smaller the panel is when it begins to open.
const OPEN_SCALE: f32 = 0.04;
/// Large, and over text as often as not, so less of it shows through than through a menu.
const PANEL_FILL: (Color, Color) = (
    Color::rgba(46, 46, 52, 0.985),
    Color::rgba(34, 34, 40, 0.99),
);
const RADIUS: f32 = 14.0;
const FRAME_RADIUS: f32 = 10.0;
/// Between the frames of two neighbours.
const FRAME_GAP: f32 = 2.0;
const FRAME_FILL: Color = Color::rgba(255, 255, 255, 0.16);
const FRAME_LINE: Color = Color::rgba(255, 255, 255, 0.30);
const PICTURE_RADIUS: f32 = 6.0;
/// A minimized window's icon in place of its picture.
const LARGE_ICON: f32 = 48.0;
const MINIMIZED_OPACITY: f32 = 0.6;
const TITLE_SIZE: f32 = 14.0;
/// The size of a window without a picture, for its proportions.
const NO_PICTURE: (f32, f32) = (1600.0, 1000.0);
const WHEEL_NOTCH: i32 = 120;

/// Looks whether Alt is still held and every window still there.
const CHECK_TIMER: usize = 1;
const CHECK_EVERY: Duration = Duration::from_millis(200);

struct Entry {
    id: WindowId,
    icon: Option<Pixels>,
    /// `None` for a minimized window, which has none.
    picture: Option<Thumbnail>,
    size: (f32, f32),
}

/// How it closes: the picture of the window chosen grows from its place to the window's.
struct Growth {
    picture: Thumbnail,
    from: RectF,
    to: RectF,
    progress: Spring,
}

pub(super) struct View {
    compositor: Compositor,
    fonts: Fonts,
    log: Rc<Log>,
    monitor: Monitor,
    scale: f32,
    entries: Vec<Entry>,
    layout: Layout,
    selected: usize,

    panel: Layer,
    back: Layer,
    frame: Frame,
    icons: Layer,
    title: Layer,

    /// The frame's left, right and top edges, in parts of the panel's width.
    place: [Spring; 3],
    opening: Spring,
    growth: Option<Growth>,
    choosing: bool,
    /// The pointer ended it.
    clicked: bool,
    /// The card the button went down on.
    pressed: Option<usize>,
    /// Where the pointer was last seen; it selects only when it moves.
    pointer: Option<PointPx>,
    turned: i32,
    /// The check is due after the commands that came before it.
    check: bool,
    clock: FrameClock,
    dirty: bool,
    lost: bool,
    began: Instant,
}

impl View {
    pub(super) fn new(
        window: WindowRef,
        opening: Opening,
        selected: usize,
        log: Rc<Log>,
    ) -> platform::Result<Self> {
        let began = Instant::now();
        let compositor = Compositor::new(window)?;
        let Opening {
            monitor, windows, ..
        } = opening;
        let entries = windows
            .into_iter()
            .map(|candidate| Entry::new(window, candidate))
            .collect();
        let layer = || compositor.create_layer();
        let mut view = Self {
            fonts: Fonts::new()?,
            panel: layer()?,
            back: layer()?,
            frame: Frame::new(&compositor)?,
            icons: layer()?,
            title: layer()?,
            scale: monitor.scale(),
            monitor,
            entries,
            layout: Layout::default(),
            selected,
            place: [Spring::new(0.0, SLIDE_SETTLE); 3],
            opening: Spring::new(0.0, OPEN_SETTLE),
            growth: None,
            choosing: true,
            clicked: false,
            pressed: None,
            pointer: None,
            turned: 0,
            check: false,
            clock: FrameClock::default(),
            dirty: true,
            lost: false,
            began,
            compositor,
            log,
        };
        view.compositor.root().add(&view.panel)?;
        for layer in [&view.back, &view.frame.layer, &view.icons, &view.title] {
            view.panel.add(layer)?;
        }
        view.arrange()?;
        Ok(view)
    }

    pub(super) fn start(&mut self, window: WindowRef) {
        self.opening.set_target(1.0);
        let mut bounds = self.monitor.bounds;
        // A window over the whole monitor makes Explorer report a full-screen program.
        bounds.bottom -= 1;
        if let Err(error) = window.set_bounds(bounds) {
            self.warn(&error);
        }
        self.pointer = window.cursor();
        self.frame(window);
        self.clock.reset();
        window.set_visible(true);
        window.set_timer(CHECK_TIMER, CHECK_EVERY);
        self.log.info(format_args!(
            "switcher opened with {} windows in {} ms",
            self.entries.len(),
            self.began.elapsed().as_millis()
        ));
    }

    pub(super) fn is_choosing(&self) -> bool {
        self.choosing && !self.lost
    }

    pub(super) fn take_clicked(&mut self) -> bool {
        std::mem::take(&mut self.clicked)
    }

    pub(super) fn is_closed(&self) -> bool {
        let grown = self
            .growth
            .as_ref()
            .is_none_or(|growth| growth.progress.is_settled());
        self.lost || (!self.choosing && self.opening.is_settled() && grown && !self.dirty)
    }

    fn warn(&self, error: &platform::Error) {
        self.log.warn(format_args!("switcher: {error}"));
    }

    fn checked(&mut self, result: platform::Result<()>) {
        if let Err(error) = result {
            self.warn(&error);
            self.lost |= error.is_device_lost() || self.compositor.is_lost();
        }
    }

    pub(super) fn command(&mut self, window: WindowRef, command: Command) {
        if !self.choosing {
            return;
        }
        let count = self.entries.len();
        match command {
            Command::Next | Command::Right => self.select((self.selected + 1) % count),
            Command::Previous | Command::Left => self.select((self.selected + count - 1) % count),
            Command::Up => self.select(self.layout.vertical(self.selected, false)),
            Command::Down => self.select(self.layout.vertical(self.selected, true)),
            Command::Close => self.request_close(self.selected),
            Command::Choose => self.choose(window),
            Command::Cancel => self.leave(),
        }
    }

    fn select(&mut self, index: usize) {
        if index == self.selected || index >= self.entries.len() {
            return;
        }
        self.selected = index;
        self.aim();
        let drawn = self.draw_title();
        self.checked(drawn);
        self.dirty = true;
    }

    /// The window goes from the panel once it has closed: its program may ask first.
    fn request_close(&self, index: usize) {
        if let Some(entry) = self.entries.get(index)
            && let Err(error) = apps::request_close(entry.id)
        {
            self.warn(&error);
        }
    }

    fn choose(&mut self, window: WindowRef) {
        let entry = &self.entries[self.selected];
        // Read before the window is restored or moves.
        self.growth = self.growth_of(window, entry);
        turn_to(entry.id);
        self.leave();
    }

    fn growth_of(&self, window: WindowRef, entry: &Entry) -> Option<Growth> {
        entry.picture.as_ref()?;
        let to = apps::bounds(entry.id)?;
        let monitor = self.monitor.bounds;
        // One on another monitor would be cut off at this one's edge.
        if !monitor.contains(to.center()) {
            return None;
        }
        let picture = self.layout.cards.get(self.selected)?.picture;
        let from = self.on_screen(&picture, self.opening.value());
        // A new one is above the others.
        let above = Thumbnail::new(window, entry.id).ok()?;
        above.show(pixels(&from), u8::MAX).ok()?;
        let mut progress = Spring::new(0.0, GROW_SETTLE);
        progress.set_target(1.0);
        Some(Growth {
            picture: above,
            from,
            to: RectF {
                left: (to.left - monitor.left) as f32,
                top: (to.top - monitor.top) as f32,
                right: (to.right - monitor.left) as f32,
                bottom: (to.bottom - monitor.top) as f32,
            },
            progress,
        })
    }

    fn leave(&mut self) {
        self.choosing = false;
        self.opening = Spring::new(self.opening.value(), LEAVE_SETTLE);
        self.opening.set_target(0.0);
        self.dirty = true;
    }

    /// Cancels when the release of Alt was not heard, and drops windows that have closed.
    fn look_around(&mut self, window: WindowRef) {
        if !self.choosing {
            return;
        }
        if !switch_keys::alt_held() {
            self.log
                .info(format_args!("switcher closed: Alt is no longer held"));
            return self.leave();
        }
        let selected = self.entries.get(self.selected).map(|entry| entry.id);
        let before = self.entries.len();
        self.entries.retain(|entry| apps::is_user_window(entry.id));
        if self.entries.len() == before {
            return;
        }
        if self.entries.is_empty() {
            window.set_visible(false);
            return self.leave();
        }
        self.pressed = None;
        self.selected = self
            .entries
            .iter()
            .position(|entry| Some(entry.id) == selected)
            .unwrap_or(self.selected.min(self.entries.len() - 1));
        let arranged = self.arrange();
        self.checked(arranged);
    }

    /// Lays the pictures out and draws all that stays still.
    fn arrange(&mut self) -> platform::Result<()> {
        let bounds = self.monitor.bounds;
        let room = (
            bounds.width() as f32 / self.scale,
            bounds.height() as f32 / self.scale,
        );
        let sizes: Vec<(f32, f32)> = self.entries.iter().map(|entry| entry.size).collect();
        self.layout = layout::arrange(&sizes, room);
        self.entries.truncate(self.layout.cards.len());
        self.selected = self.selected.min(self.entries.len().saturating_sub(1));
        let (width, height) = self.panel_size();
        self.back.set_image(Some(&draw_background(
            &self.compositor,
            width,
            height,
            RADIUS * self.scale,
            PANEL_FILL,
        )?))?;
        if let Some(card) = self.layout.cards.first() {
            let tall = (card.rect.bottom - card.rect.top - 2.0 * FRAME_GAP) * self.scale;
            self.frame
                .draw(&self.compositor, tall, FRAME_RADIUS * self.scale)?;
        }
        self.draw_icons()?;
        self.draw_title()?;
        self.aim();
        self.place = self
            .place
            .map(|spring| Spring::new(spring.target(), SLIDE_SETTLE));
        self.dirty = true;
        Ok(())
    }

    /// In pixels.
    fn panel_size(&self) -> (f32, f32) {
        let (width, height) = self.layout.size;
        ((width * self.scale).ceil(), (height * self.scale).ceil())
    }

    /// Sends the frame to the selected picture.
    fn aim(&mut self) {
        let Some(card) = self.layout.cards.get(self.selected) else {
            return;
        };
        let whole = self.layout.size.0;
        let edges = [card.rect.left, card.rect.right, card.rect.top];
        for (spring, edge) in self.place.iter_mut().zip(edges) {
            spring.set_target(edge / whole);
        }
    }

    fn draw_icons(&self) -> platform::Result<()> {
        self.icons.clear()?;
        for (entry, card) in self.entries.iter().zip(&self.layout.cards) {
            if let Some(icon) = &entry.icon {
                self.draw_icon(icon, layout::ICON, card.icon, 1.0)?;
            }
            if entry.picture.is_some() {
                continue;
            }
            let RectF {
                left,
                top,
                right,
                bottom,
            } = card.picture;
            let plate = self.compositor.create_layer()?;
            plate.set_image(Some(&rounded(
                &self.compositor,
                (right - left) * self.scale,
                (bottom - top) * self.scale,
                PICTURE_RADIUS * self.scale,
                style::HOVER_FILL,
            )?))?;
            plate.set_transform(Transform::translate(
                (left * self.scale).round(),
                (top * self.scale).round(),
            ))?;
            self.icons.add(&plate)?;
            if let Some(icon) = &entry.icon {
                let middle = ((left + right) / 2.0, (top + bottom) / 2.0);
                self.draw_icon(icon, LARGE_ICON, middle, MINIMIZED_OPACITY)?;
            }
        }
        Ok(())
    }

    fn draw_icon(
        &self,
        icon: &Pixels,
        edge: f32,
        middle: (f32, f32),
        opacity: f32,
    ) -> platform::Result<()> {
        let size = (edge * self.scale).round();
        let image = self
            .compositor
            .image_from_pixels(icon, size as u32, size as u32)?;
        let layer = self.compositor.create_layer()?;
        layer.set_image(Some(&image))?;
        layer.set_opacity(opacity)?;
        layer.set_transform(Transform::translate(
            (middle.0 * self.scale - size / 2.0).round(),
            (middle.1 * self.scale - size / 2.0).round(),
        ))?;
        self.icons.add(&layer)
    }

    fn draw_title(&self) -> platform::Result<()> {
        let title = self
            .entries
            .get(self.selected)
            .map(|entry| apps::title(entry.id))
            .unwrap_or_default();
        if title.is_empty() {
            return self.title.set_image(None);
        }
        let (width, height) = self.panel_size();
        let font = Font {
            family: style::TEXT_FONT,
            size: TITLE_SIZE * self.scale,
            weight: 400,
        };
        let room = width - 4.0 * layout::PADDING * self.scale;
        let text = self.fonts.layout_within(&title, font, room)?;
        let mut drawn = Ok(());
        let image = self.compositor.create_image(
            text.width.ceil() as u32 + 2,
            text.height.ceil() as u32,
            |canvas| drawn = canvas.draw_text(&text, 1.0, 0.0, style::TEXT_COLOR),
        )?;
        drawn?;
        self.title.set_image(Some(&image))?;
        let middle = height - (layout::PADDING + layout::TITLE) / 2.0 * self.scale;
        self.title.set_transform(Transform::translate(
            ((width - text.width) / 2.0).round(),
            (middle - text.height / 2.0).round(),
        ))
    }

    /// Where the panel's top-left corner is, and how large it is, when open so far.
    fn panel_place(&self, open: f32) -> Transform {
        let (width, height) = self.panel_size();
        let bounds = self.monitor.bounds;
        let scale = 1.0 - OPEN_SCALE * (1.0 - open);
        let (left, top) = (
            (bounds.width() as f32 - width * scale) / 2.0,
            (bounds.height() as f32 - height * scale) / 2.0,
        );
        let still = scale == 1.0;
        Transform {
            scale_x: scale,
            scale_y: scale,
            x: if still { left.round() } else { left },
            y: if still { top.round() } else { top },
        }
    }

    /// A rectangle of the panel in client pixels.
    fn on_screen(&self, rect: &RectF, open: f32) -> RectF {
        let place = self.panel_place(open);
        let scale = self.scale * place.scale_x;
        RectF {
            left: place.x + rect.left * scale,
            top: place.y + rect.top * scale,
            right: place.x + rect.right * scale,
            bottom: place.y + rect.bottom * scale,
        }
    }

    /// Makes one frame if anything changed. Returns whether it drew.
    pub(super) fn frame(&mut self, window: WindowRef) -> bool {
        if std::mem::take(&mut self.check) {
            self.look_around(window);
        }
        let growing = self
            .growth
            .as_ref()
            .is_some_and(|growth| !growth.progress.is_settled());
        let settled =
            self.opening.is_settled() && !growing && self.place.iter().all(Spring::is_settled);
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
        let moved = self.dirty || !self.opening.is_settled();
        self.dirty = false;
        self.opening.step(step);
        for spring in &mut self.place {
            spring.step(step);
        }
        if let Some(growth) = &mut self.growth {
            growth.progress.step(step);
        }
        let drawn = self.draw(moved);
        self.checked(drawn);
        true
    }

    fn draw(&self, moved: bool) -> platform::Result<()> {
        let open = self.opening.value().clamp(0.0, 1.0);
        if moved {
            self.panel.set_transform(self.panel_place(open))?;
            self.panel.set_opacity(open)?;
            for (entry, card) in self.entries.iter().zip(&self.layout.cards) {
                // One that has just closed fails; the next check drops it.
                if let Some(picture) = &entry.picture {
                    let place = pixels(&self.on_screen(&card.picture, open));
                    let _ = picture.show(place, (open * 255.0).round() as u8);
                }
            }
        }
        if let Some(growth) = &self.growth {
            let part = growth.progress.value().clamp(0.0, 1.0);
            let place = between(&growth.from, &growth.to, part);
            // The window may have closed on being chosen.
            let _ = growth.picture.show(pixels(&place), u8::MAX);
        }
        let [left, right, top] = &self.place;
        let whole = self.layout.size.0;
        self.frame.place(
            ((left.value() * whole + FRAME_GAP) * self.scale).round(),
            ((right.value() * whole - FRAME_GAP) * self.scale).round(),
            ((top.value() * whole + FRAME_GAP) * self.scale).round(),
        )?;
        self.compositor.commit()
    }

    fn card_at(&self, point: PointPx) -> Option<usize> {
        let (x, y) = self.along(point);
        self.layout.card_at(x, y)
    }

    fn is_outside(&self, point: PointPx) -> bool {
        let (x, y) = self.along(point);
        x < 0.0 || y < 0.0 || x >= self.layout.size.0 || y >= self.layout.size.1
    }

    /// A client point in DIPs from the panel's corner.
    fn along(&self, point: PointPx) -> (f32, f32) {
        let place = self.panel_place(1.0);
        (
            (point.x as f32 - place.x) / self.scale,
            (point.y as f32 - place.y) / self.scale,
        )
    }
}

impl Entry {
    fn new(window: WindowRef, candidate: Candidate) -> Self {
        let Candidate { id, icon } = candidate;
        let picture = (!apps::is_minimized(id))
            .then(|| Thumbnail::new(window, id).ok())
            .flatten();
        let size = picture.as_ref().and_then(Thumbnail::size);
        Self {
            id,
            icon,
            // Without a size there is nothing to show either.
            picture: picture.filter(|_| size.is_some()),
            size: size.map_or(NO_PICTURE, |(width, height)| (width as f32, height as f32)),
        }
    }
}

impl Handler for View {
    fn event(&mut self, window: WindowRef, event: Event) {
        if !self.choosing {
            return;
        }
        match event {
            Event::PointerMove(point) => {
                // Showing the window under a pointer at rest sends a move too.
                if self.pointer != Some(point) {
                    self.pointer = Some(point);
                    if let Some(index) = self.card_at(point) {
                        self.select(index);
                    }
                }
            }
            Event::ButtonDown(Button::Left, point) => {
                self.pressed = self.card_at(point);
                if self.is_outside(point) {
                    self.clicked = true;
                    self.leave();
                }
            }
            Event::ButtonUp(Button::Left, point) => {
                if let Some(index) = self.pressed.take()
                    && self.card_at(point) == Some(index)
                {
                    self.select(index);
                    self.clicked = true;
                    self.choose(window);
                }
            }
            Event::MiddleClick(point) => {
                if let Some(index) = self.card_at(point) {
                    self.request_close(index);
                }
            }
            Event::Wheel(turn) => {
                self.turned += turn;
                let command = match self.turned {
                    WHEEL_NOTCH.. => Command::Next,
                    turned if turned <= -WHEEL_NOTCH => Command::Previous,
                    _ => return,
                };
                self.turned = 0;
                self.command(window, command);
            }
            Event::Timer(CHECK_TIMER) => self.check = true,
            Event::DisplayChanged | Event::CloseRequested | Event::SessionEnding => {
                self.clicked = true;
                self.leave();
            }
            _ => {}
        }
    }
}

fn pixels(rect: &RectF) -> RectPx {
    RectPx {
        left: rect.left.round() as i32,
        top: rect.top.round() as i32,
        right: rect.right.round() as i32,
        bottom: rect.bottom.round() as i32,
    }
}

fn between(from: &RectF, to: &RectF, part: f32) -> RectF {
    let mix = |a: f32, b: f32| a + (b - a) * part;
    RectF {
        left: mix(from.left, to.left),
        top: mix(from.top, to.top),
        right: mix(from.right, to.right),
        bottom: mix(from.bottom, to.bottom),
    }
}

/// The rounded frame around the selected picture. Its ends keep their shape while its width
/// follows the picture's.
struct Frame {
    layer: Layer,
    parts: [Layer; 3],
    /// The width of the image, and of each end in it, in pixels.
    width: f32,
    cap: f32,
}

impl Frame {
    fn new(compositor: &Compositor) -> platform::Result<Self> {
        let layer = compositor.create_layer()?;
        let parts = [
            compositor.create_layer()?,
            compositor.create_layer()?,
            compositor.create_layer()?,
        ];
        for part in &parts {
            part.set_hard_edges()?;
            layer.add(part)?;
        }
        Ok(Self {
            layer,
            parts,
            width: 0.0,
            cap: 0.0,
        })
    }

    fn draw(&mut self, compositor: &Compositor, height: f32, radius: f32) -> platform::Result<()> {
        let cap = radius.ceil() + 1.0;
        let width = 2.0 * cap + 1.0;
        let height = height.round();
        let line = RectF {
            left: 0.5,
            top: 0.5,
            right: width - 0.5,
            bottom: height - 0.5,
        };
        let mut drawn = Ok(());
        let image = compositor.create_image(width as u32, height as u32, |canvas| {
            drawn = canvas
                .fill_round_rect(line, radius, Paint::Solid(FRAME_FILL))
                .and_then(|()| {
                    canvas.stroke_round_rect(line, radius, 1.0, Paint::Solid(FRAME_LINE))
                });
        })?;
        drawn?;
        let clips = [(0.0, cap), (cap, cap + 1.0), (cap + 1.0, width)];
        for (part, (left, right)) in self.parts.iter().zip(clips) {
            part.set_image(Some(&image))?;
            part.set_clip(Some(RectF {
                left,
                top: 0.0,
                right,
                bottom: height,
            }))?;
        }
        (self.width, self.cap) = (width, cap);
        Ok(())
    }

    fn place(&self, left: f32, right: f32, top: f32) -> platform::Result<()> {
        let middle = (right - left - 2.0 * self.cap).max(0.0);
        let [start, stretch, end] = &self.parts;
        start.set_transform(Transform::translate(left, top))?;
        // The image column at `cap` lands at `left + cap` and spans `middle` pixels.
        stretch.set_transform(Transform {
            scale_x: middle,
            scale_y: 1.0,
            x: left + self.cap - self.cap * middle,
            y: top,
        })?;
        end.set_transform(Transform::translate(right - self.width, top))
    }
}
