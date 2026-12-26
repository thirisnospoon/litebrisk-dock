//! The window of a quick look: the file's name over what it shows. It never takes the focus,
//! so the arrow keys go on moving the selection in Explorer, and the look follows.

use std::time::Duration;

use domain::clock::FrameClock;
use domain::spring::Spring;
use platform::RectPx;
use platform::apps::{self, WindowId};
use platform::close_keys::CloseKeys;
use platform::compose::{Color, Compositor, Layer, RectF, Transform};
use platform::explorer::SelectionWatch;
use platform::film::{Film, Progress};
use platform::monitor::Monitor;
use platform::pictures;
use platform::shell::Pixels;
use platform::signal::Signal;
use platform::text::{Font, Fonts, Text};
use platform::window::{Event, Handler, HitRegion, WindowRef};

use super::content::{Content, Loader, Request, Shown};
use crate::dock::draw::{LARGE_FILL, draw_background};
use crate::dock::{style, unfold};

/// The most of the monitor it takes, along each side.
const PART: f32 = 0.72;
const RADIUS: f32 = 14.0;
const PADDING: f32 = 14.0;
const HEADER: f32 = 40.0;
const NAME_SIZE: f32 = 14.0;
const ABOUT_SIZE: f32 = 12.0;
/// Between the name and what is said about it.
const SPACE: f32 = 12.0;
/// Narrow pictures leave room for the name.
const MIN_WIDTH: f32 = 380.0;
const MIN_HEIGHT: f32 = 160.0;
/// The part of the room a text takes, and its size.
const TEXT_WIDTH: f32 = 860.0;
const TEXT_SIZE: f32 = 13.0;
const TEXT_FONT: &str = "Cascadia Mono";
const LINES_A_NOTCH: f32 = 3.0;
const NOTCH: f32 = 120.0;
const INK: Color = Color::rgba(255, 255, 255, 0.92);
const FAINT: Color = Color::rgba(255, 255, 255, 0.6);

/// A long text, of which a part shows.
struct Scroll {
    text: Text,
    room: (f32, f32),
    at: f32,
}

pub(super) struct View {
    source: WindowId,
    loader: Loader,
    /// Raised when the selection or the window in front changed.
    selection: Signal,
    film_signal: Signal,
    _watch: SelectionWatch,
    _keys: CloseKeys,

    fonts: Fonts,
    /// The size of the window, and of what may be inside it, in pixels.
    size: (f32, f32),
    room: (u32, u32),
    place: RectPx,
    scale: f32,

    film: Option<Film>,
    /// What waits for the film to tell its size.
    waiting: Option<Shown>,
    scroll: Option<Scroll>,
    /// The wheel's turns that did not make a page yet.
    turned: i32,
    has_pages: bool,

    /// Of what shows, in pixels.
    panel_size: (f32, f32),
    panel: Layer,
    back: Layer,
    header: Layer,
    body: Layer,
    opening: Spring,
    closing: bool,
    clock: FrameClock,
    dirty: bool,
    /// Dropped last.
    compositor: Compositor,
}

impl View {
    pub(super) fn new(
        window: WindowRef,
        source: WindowId,
        monitor: &Monitor,
    ) -> platform::Result<Self> {
        let scale = monitor.scale();
        let work = monitor.work;
        let size = (
            (work.width() as f32 * PART).round(),
            (work.height() as f32 * PART).round(),
        );
        let inside = |side: f32, taken: f32| (side - taken * scale).max(1.0) as u32;
        let room = (
            inside(size.0, 2.0 * PADDING),
            inside(size.1, HEADER + PADDING),
        );
        let left = work.left + (work.width() - size.0 as i32) / 2;
        let top = work.top + (work.height() - size.1 as i32) / 2;
        let selection = Signal::new(window.waker());
        let loader = Loader::spawn(window.waker(), room);
        let compositor = Compositor::new(window)?;
        let view = Self {
            source,
            loader,
            _watch: SelectionWatch::new(source, &selection)?,
            selection,
            film_signal: Signal::new(window.waker()),
            _keys: CloseKeys::new(window)?,
            fonts: Fonts::new()?,
            size,
            room,
            place: RectPx {
                left,
                top,
                right: left + size.0 as i32,
                bottom: top + size.1 as i32,
            },
            scale,
            film: None,
            waiting: None,
            scroll: None,
            turned: 0,
            has_pages: false,
            panel_size: (0.0, 0.0),
            panel: compositor.create_layer()?,
            back: compositor.create_layer()?,
            header: compositor.create_layer()?,
            body: compositor.create_layer()?,
            opening: Spring::new(0.0, style::OPEN_SETTLE),
            closing: false,
            clock: FrameClock::default(),
            dirty: false,
            compositor,
        };
        view.compositor.root().add(&view.panel)?;
        for layer in [&view.back, &view.header, &view.body] {
            view.panel.add(layer)?;
        }
        Ok(view)
    }

    pub(super) fn start(&self, window: WindowRef) {
        // Without a place it would show nothing, and the first frame tells why.
        let _ = window.set_bounds(self.place);
        self.loader.ask(Request::Follow);
    }

    pub(super) fn is_closed(&self) -> bool {
        self.closing && self.opening.is_settled()
    }

    fn close(&mut self) {
        self.closing = true;
        if let Some(film) = &self.film {
            // One that cannot pause ends with the process.
            let _ = film.pause();
        }
        self.opening.retime(style::CLOSE_SETTLE);
        self.opening.set_target(0.0);
        self.dirty = true;
    }

    /// Looks what changed and draws one frame. Returns whether another one is needed.
    pub(super) fn frame(&mut self, window: WindowRef) -> platform::Result<bool> {
        if self.selection.take() && !self.closing {
            if apps::foreground().is_some_and(|front| front != self.source) {
                self.close();
            } else {
                self.loader.ask(Request::Follow);
            }
        }
        match self.loader.take().transpose()? {
            Some(Some(shown)) if !self.closing => self.receive(window, shown)?,
            // Nothing is selected.
            Some(None) => self.close(),
            _ => {}
        }
        if self.film_signal.take() {
            self.film_told(window)?;
        }
        if !self.dirty && self.opening.is_settled() {
            self.clock.reset();
            return Ok(false);
        }
        let (next, period) = self.compositor.next_frame()?;
        self.opening.step(self.clock.step(next, period));
        self.dirty = false;
        let open = self.opening.value().clamp(0.0, 1.0);
        let panel = self.panel_rect();
        self.panel.set_opacity(unfold::opacity(open))?;
        self.panel
            .set_transform(unfold::transform(panel, open, self.scale))?;
        self.compositor.commit()?;
        Ok(true)
    }

    fn receive(&mut self, window: WindowRef, shown: Shown) -> platform::Result<()> {
        self.film = None;
        self.waiting = None;
        self.scroll = None;
        self.turned = 0;
        self.has_pages = matches!(shown.content, Content::Page(_));
        if let Content::Film(path) = &shown.content {
            match Film::open(path, self.film_signal.clone()) {
                Ok(film) => {
                    self.film = Some(film);
                    self.waiting = Some(shown);
                }
                Err(_) => self.loader.ask(Request::IconOnly),
            }
            return Ok(());
        }
        let body = match &shown.content {
            Content::Picture(pixels) | Content::Page(pixels) => self.show_pixels(pixels)?,
            Content::Icon(Some(pixels)) => self.show_pixels(pixels)?,
            Content::Text(text) => self.show_text(text)?,
            Content::Icon(None) | Content::Film(_) => {
                self.empty_body()?;
                (0.0, 0.0)
            }
        };
        self.show(window, &shown.name, &shown.about, body)
    }

    /// The film knows its size, or cannot be played.
    fn film_told(&mut self, window: WindowRef) -> platform::Result<()> {
        let (Some(film), Some(waiting)) = (&self.film, &self.waiting) else {
            return Ok(());
        };
        let (size, about) = match film.progress() {
            Progress::Opening => return Ok(()),
            Progress::Failed => {
                self.film = None;
                self.waiting = None;
                self.loader.ask(Request::IconOnly);
                return Ok(());
            }
            Progress::Ready(size) => {
                let length = film.length().map(|seconds| length(seconds) + ", ");
                (size, length.unwrap_or_default() + &waiting.about)
            }
        };
        let name = waiting.name.clone();
        self.waiting = None;
        let body = match size {
            Some(full) => {
                let (width, height) = pictures::fit(full, self.room);
                let layer = film.layer(&self.compositor, (width, height))?;
                self.empty_body()?;
                self.body.add(&layer)?;
                (width as f32, height as f32)
            }
            None => {
                self.empty_body()?;
                (0.0, 0.0)
            }
        };
        if let Some(film) = &self.film {
            film.play()?;
        }
        self.show(window, &name, &about, body)
    }

    fn empty_body(&self) -> platform::Result<()> {
        self.body.clear()?;
        self.body.set_image(None)
    }

    fn show_pixels(&self, pixels: &Pixels) -> platform::Result<(f32, f32)> {
        self.empty_body()?;
        let (width, height) = (pixels.width, pixels.height);
        let image = self.compositor.image_from_pixels(pixels, width, height)?;
        self.body.set_image(Some(&image))?;
        Ok((width as f32, height as f32))
    }

    fn show_text(&mut self, text: &str) -> platform::Result<(f32, f32)> {
        let width = (TEXT_WIDTH * self.scale).min(self.room.0 as f32);
        let text = self
            .fonts
            .page(text, self.font(TEXT_FONT, TEXT_SIZE, 400), width)?;
        let height = text.height.ceil().min(self.room.1 as f32);
        self.scroll = Some(Scroll {
            text,
            room: (width, height),
            at: 0.0,
        });
        self.empty_body()?;
        self.draw_text()?;
        Ok((width, height))
    }

    fn draw_text(&self) -> platform::Result<()> {
        let Some(scroll) = &self.scroll else {
            return Ok(());
        };
        let (width, height) = scroll.room;
        let whole = RectF {
            left: 0.0,
            top: 0.0,
            right: width,
            bottom: height,
        };
        let mut drawn = Ok(());
        let image = self
            .compositor
            .create_image(width as u32, height as u32, |canvas| {
                drawn = canvas.clipped(whole, |canvas| {
                    canvas.draw_text(&scroll.text, 0.0, -scroll.at, INK)
                });
            })?;
        drawn?;
        self.body.set_image(Some(&image))
    }

    fn font(&self, family: &'static str, size: f32, weight: u16) -> Font {
        Font {
            family,
            size: size * self.scale,
            weight,
        }
    }

    /// Fits the panel around a body of this size and opens it if it is not open.
    fn show(
        &mut self,
        window: WindowRef,
        name: &str,
        about: &str,
        body: (f32, f32),
    ) -> platform::Result<()> {
        let px = |dips: f32| (dips * self.scale).round();
        let (padding, header) = (px(PADDING), px(HEADER));
        let width = (body.0 + 2.0 * padding).max(px(MIN_WIDTH)).min(self.size.0);
        let height = (body.1 + header + padding)
            .max(if body.1 > 0.0 { px(MIN_HEIGHT) } else { header })
            .min(self.size.1);
        if (width, height) != self.panel_size {
            self.panel_size = (width, height);
            let radius = RADIUS * self.scale;
            let back = draw_background(&self.compositor, width, height, radius, LARGE_FILL)?;
            self.back.set_image(Some(&back))?;
        }
        let inside = width - 2.0 * padding;
        let about = self.fonts.layout_within(
            about,
            self.font(style::TEXT_FONT, ABOUT_SIZE, 400),
            inside,
        )?;
        let left = (inside - about.width - px(SPACE)).max(0.0);
        let name =
            self.fonts
                .layout_within(name, self.font(style::TEXT_FONT, NAME_SIZE, 600), left)?;
        let mut drawn = Ok(());
        let middle = |text: &Text| ((header - text.height) / 2.0).round();
        let image = self
            .compositor
            .create_image(inside as u32, header as u32, |canvas| {
                drawn = canvas
                    .draw_text(&name, 0.0, middle(&name), INK)
                    .and_then(|()| {
                        let at = (inside - about.width).round();
                        canvas.draw_text(&about, at, middle(&about), FAINT)
                    });
            })?;
        drawn?;
        self.header.set_image(Some(&image))?;
        self.header
            .set_transform(Transform::translate(padding, 0.0))?;
        let free = (height - header - padding - body.1).max(0.0);
        self.body.set_transform(Transform::translate(
            ((width - body.0) / 2.0).round(),
            header + (free / 2.0).round(),
        ))?;
        let panel = self.panel_rect();
        window.set_hit_region(HitRegion::Rects(&[RectPx {
            left: panel.left as i32,
            top: panel.top as i32,
            right: panel.right as i32,
            bottom: panel.bottom as i32,
        }]))?;
        if self.opening.target() == 0.0 && !self.closing {
            self.opening.set_target(1.0);
            self.clock.reset();
            window.set_visible(true);
        }
        self.dirty = true;
        Ok(())
    }

    /// In the middle of the window, in client pixels.
    fn panel_rect(&self) -> RectF {
        let (width, height) = self.panel_size;
        let left = ((self.size.0 - width) / 2.0).round();
        let top = ((self.size.1 - height) / 2.0).round();
        RectF {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    fn wheel(&mut self, turn: i32) -> platform::Result<()> {
        if self.has_pages {
            self.turned += turn;
            let pages = self.turned / NOTCH as i32;
            if pages != 0 {
                self.turned -= pages * NOTCH as i32;
                self.loader.ask(Request::Turn(pages));
            }
            return Ok(());
        }
        let line = TEXT_SIZE * 1.35 * self.scale;
        let Some(scroll) = &mut self.scroll else {
            return Ok(());
        };
        let last = (scroll.text.height - scroll.room.1).max(0.0);
        let at = scroll.at + turn as f32 / NOTCH * LINES_A_NOTCH * line;
        let at = at.clamp(0.0, last).round();
        if at != scroll.at {
            scroll.at = at;
            self.draw_text()?;
            self.dirty = true;
        }
        Ok(())
    }
}

impl Handler for View {
    fn event(&mut self, _: WindowRef, event: Event) {
        match event {
            Event::Wheel(turn) => {
                // A failure shows again in the next frame, which ends the look.
                let _ = self.wheel(turn);
            }
            Event::CloseRequested | Event::DisplayChanged | Event::SessionEnding => self.close(),
            _ => {}
        }
    }
}

/// "1:05" or "1:02:03".
fn length(seconds: f64) -> String {
    let all = Duration::from_secs_f64(seconds.clamp(0.0, 1e6)).as_secs();
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_reads_like_a_clock() {
        assert_eq!(length(65.4), "1:05");
        assert_eq!(length(3723.0), "1:02:03");
    }
}
