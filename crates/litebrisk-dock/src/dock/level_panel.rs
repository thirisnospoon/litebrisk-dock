//! The panel the volume and brightness keys show (ADR 0023): a bar above the dock that fills up
//! to the level. Its window exists only while it is open.

use std::rc::Rc;
use std::time::Duration;

use domain::clock::FrameClock;
use domain::spring::Spring;
use platform::RectPx;
use platform::compose::{Color, Compositor, Layer, Paint, RectF};
use platform::monitor::Monitor;
use platform::sound::Volume;
use platform::text::{Font, Fonts};
use platform::window::{Event, Handler, Options, Window, WindowRef};
use store::Log;

use super::draw::{LARGE_FILL, draw_background};
use super::status::{BRIGHTNESS, Known, sound_sign};
use super::{style, unfold};
use crate::product;

const LEVEL_SETTLE: Duration = Duration::from_millis(360);
/// How long the panel stays after the last key.
const LINGER: Duration = Duration::from_millis(1400);
const SIZE: (f32, f32) = (240.0, 46.0);
const RADIUS: f32 = 14.0;
/// Between the panel and the dock.
const GAP: f32 = 18.0;
/// The outline that stays visible around the filled part.
const EDGE: f32 = 1.0;
const GLYPH_SIZE: f32 = 20.0;
const GLYPH_LEFT: f32 = 16.0;
const NUMBER_SIZE: f32 = 14.0;
const NUMBER_RIGHT: f32 = 18.0;
const FILL: Color = Color::rgba(255, 255, 255, 0.96);
/// The glyph and the number where the panel is filled, and where it is not.
const ON_FILL: Color = Color::rgba(40, 40, 46, 1.0);
const ON_PANEL: Color = Color::rgba(255, 255, 255, 0.92);

const LEAVE_TIMER: usize = 1;

/// What the panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shown {
    Sound(Volume),
    /// The brightness of the screen, in percent.
    Screen(u8),
}

impl Shown {
    fn glyph(self) -> Option<&'static str> {
        match self {
            Self::Sound(volume) => sound_sign(&Known::Is(volume)).lit,
            Self::Screen(_) => Some(BRIGHTNESS),
        }
    }

    fn percent(self) -> u8 {
        match self {
            Self::Sound(volume) => volume.percent,
            Self::Screen(percent) => percent,
        }
    }

    /// How much of the bar is filled. A sound that is off fills none.
    fn level(self) -> f32 {
        match self {
            Self::Sound(volume) if volume.muted => 0.0,
            _ => f32::from(self.percent()) / 100.0,
        }
    }
}

pub(super) struct LevelPanel {
    window: Option<Window<View>>,
    log: Rc<Log>,
}

impl LevelPanel {
    pub(super) fn new(log: Rc<Log>) -> Self {
        Self { window: None, log }
    }

    /// Shows `shown` on `monitor`, above the `bottom` pixels the dock has there.
    pub(super) fn show(&mut self, shown: Shown, monitor: Monitor, bottom: i32) {
        let changed = self
            .window
            .as_ref()
            .and_then(|window| window.with(|view, window| view.change(window, shown, &monitor)));
        if changed == Some(true) {
            return;
        }
        self.window = None;
        let options = Options {
            class: product::LEVEL_CLASS,
            title: product::TITLE,
            topmost: true,
            tool: true,
            no_activate: true,
            composited: true,
            click_through: true,
        };
        let log = Rc::clone(&self.log);
        match Window::create(options, |window| View::new(window, shown, monitor, log)) {
            Ok(window) => {
                window.with(|view, window| view.start(window, bottom));
                self.window = Some(window);
            }
            Err(error) => self.log.error(format_args!("level panel: {error}")),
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
    shown: Shown,

    panel: Layer,
    /// The empty bar with its glyph and number, and the same filled, cut off at the level.
    empty: Layer,
    filled: Layer,

    /// From 0 to 1.
    level: Spring,
    opening: Spring,
    clock: FrameClock,
    dirty: bool,
    lost: bool,
}

impl View {
    fn new(
        window: WindowRef,
        shown: Shown,
        monitor: Monitor,
        log: Rc<Log>,
    ) -> platform::Result<Self> {
        let compositor = Compositor::new(window)?;
        let view = Self {
            fonts: Fonts::new()?,
            panel: compositor.create_layer()?,
            empty: compositor.create_layer()?,
            filled: compositor.create_layer()?,
            level: Spring::new(shown.level(), LEVEL_SETTLE),
            opening: Spring::new(0.0, style::OPEN_SETTLE),
            clock: FrameClock::default(),
            dirty: true,
            lost: false,
            scale: monitor.scale(),
            monitor,
            shown,
            compositor,
            log,
        };
        view.compositor.root().add(&view.panel)?;
        let (width, height) = view.size();
        let back = view.compositor.create_layer()?;
        back.set_image(Some(&draw_background(
            &view.compositor,
            width,
            height,
            RADIUS * view.scale,
            LARGE_FILL,
        )?))?;
        for layer in [&back, &view.empty, &view.filled] {
            view.panel.add(layer)?;
        }
        view.draw_level()?;
        Ok(view)
    }

    fn start(&mut self, window: WindowRef, bottom: i32) {
        self.opening.set_target(1.0);
        let bounds = self.monitor.bounds;
        let (width, height) = self.size();
        let left = bounds.left + (bounds.width() - width as i32) / 2;
        let top = bounds.bottom - bottom - (GAP * self.scale) as i32 - height as i32;
        let placed = window.set_bounds(RectPx {
            left,
            top,
            right: left + width as i32,
            // Room to rise from.
            bottom: top + height as i32 + (style::RISE * self.scale).ceil() as i32,
        });
        self.checked(placed);
        self.frame();
        self.clock.reset();
        window.set_visible(true);
        window.set_timer(LEAVE_TIMER, LINGER);
    }

    /// Shows another level, also while it is closing. False when that needs a new window.
    fn change(&mut self, window: WindowRef, shown: Shown, monitor: &Monitor) -> bool {
        if self.lost || self.monitor != *monitor {
            return false;
        }
        if self.shown != shown {
            self.shown = shown;
            self.level.set_target(shown.level());
            let drawn = self.draw_level();
            self.checked(drawn);
        }
        if self.opening.target() == 0.0 {
            self.opening.retime(style::OPEN_SETTLE);
            self.opening.set_target(1.0);
        }
        window.set_timer(LEAVE_TIMER, LINGER);
        self.dirty = true;
        true
    }

    fn is_closed(&self) -> bool {
        self.lost || (self.opening.target() == 0.0 && self.opening.is_settled() && !self.dirty)
    }

    fn checked(&mut self, result: platform::Result<()>) {
        if let Err(error) = result {
            self.log.warn(format_args!("level panel: {error}"));
            self.lost |= error.is_device_lost() || self.compositor.is_lost();
        }
    }

    /// In pixels.
    fn size(&self) -> (f32, f32) {
        ((SIZE.0 * self.scale).round(), (SIZE.1 * self.scale).round())
    }

    fn draw_level(&self) -> platform::Result<()> {
        self.draw_bar(&self.empty, None, ON_PANEL)?;
        self.draw_bar(&self.filled, Some(FILL), ON_FILL)
    }

    fn draw_bar(&self, layer: &Layer, fill: Option<Color>, ink: Color) -> platform::Result<()> {
        let (width, height) = self.size();
        let font = |family, size: f32, weight| Font {
            family,
            size: size * self.scale,
            weight,
        };
        let glyph = self
            .shown
            .glyph()
            .map(|glyph| {
                self.fonts
                    .layout(glyph, font(style::ICON_FONT, GLYPH_SIZE, 400))
            })
            .transpose()?;
        let number = self.fonts.layout(
            &self.shown.percent().to_string(),
            font(style::TEXT_FONT, NUMBER_SIZE, 600),
        )?;
        let edge = (EDGE * self.scale).round();
        let inner = RectF {
            left: edge,
            top: edge,
            right: width - edge,
            bottom: height - edge,
        };
        let radius = RADIUS * self.scale - edge;
        let mut drawn = Ok(());
        let image = self
            .compositor
            .create_image(width as u32, height as u32, |canvas| {
                let middle = |text: &platform::text::Text| ((height - text.height) / 2.0).round();
                drawn = fill
                    .map_or(Ok(()), |fill| {
                        canvas.fill_round_rect(inner, radius, Paint::Solid(fill))
                    })
                    .and_then(|()| match &glyph {
                        Some(glyph) => {
                            let left = (GLYPH_LEFT * self.scale).round();
                            canvas.draw_text(glyph, left, middle(glyph), ink)
                        }
                        None => Ok(()),
                    })
                    .and_then(|()| {
                        let left = (width - NUMBER_RIGHT * self.scale - number.width).round();
                        canvas.draw_text(&number, left, middle(&number), ink)
                    });
            })?;
        drawn?;
        layer.set_image(Some(&image))
    }

    fn frame(&mut self) -> bool {
        let settled = self.opening.is_settled() && self.level.is_settled();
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
        self.level.step(step);
        let drawn = self.draw();
        self.checked(drawn);
        true
    }

    fn draw(&self) -> platform::Result<()> {
        let open = self.opening.value().clamp(0.0, 1.0);
        let (width, height) = self.size();
        let rect = RectF {
            left: 0.0,
            top: 0.0,
            right: width,
            bottom: height,
        };
        self.panel
            .set_transform(unfold::transform(rect, open, self.scale))?;
        self.panel.set_opacity(unfold::opacity(open))?;
        let at = width * self.level.value().clamp(0.0, 1.0);
        // The empty bar's glyph would show around the edges of the filled one's.
        self.empty.set_clip(Some(RectF { left: at, ..rect }))?;
        self.filled.set_clip(Some(RectF { right: at, ..rect }))?;
        self.compositor.commit()
    }
}

impl Handler for View {
    fn event(&mut self, window: WindowRef, event: Event) {
        let leaves = matches!(
            event,
            Event::Timer(LEAVE_TIMER)
                | Event::DisplayChanged
                | Event::CloseRequested
                | Event::SessionEnding
        );
        if leaves {
            window.kill_timer(LEAVE_TIMER);
            self.opening.retime(style::CLOSE_SETTLE);
            self.opening.set_target(0.0);
            self.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_muted_sound_keeps_its_number_and_fills_nothing() {
        let muted = Shown::Sound(Volume {
            percent: 60,
            muted: true,
        });
        assert_eq!((muted.percent(), muted.level()), (60, 0.0));
        assert_eq!(Shown::Screen(50).level(), 0.5);
    }
}
