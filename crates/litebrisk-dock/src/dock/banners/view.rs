//! The card's window. It takes no input but over its cross: the banner below it does.

use std::rc::Rc;
use std::time::Duration;

use domain::clock::FrameClock;
use domain::spring::Spring;
use platform::compose::{Color, Compositor, Layer, Paint, RectF, Transform};
use platform::monitor::Monitor;
use platform::text::{Font, Fonts, Text};
use platform::window::{Button, Event, Handler, WindowRef};
use platform::{PointPx, RectPx};
use store::Log;

use super::super::draw::{LARGE_FILL, draw_background, rounded};
use super::super::{style, unfold};
use super::{Card, ICON};

const WIDTH: f32 = 364.0;
/// Between the card and the edges of the banner's window.
const MARGIN: f32 = 16.0;
const RADIUS: f32 = 16.0;
const PAD: f32 = 14.0;
const GAP: f32 = 12.0;
const APP_SIZE: f32 = 11.5;
const TITLE_SIZE: f32 = 14.0;
const BODY_SIZE: f32 = 13.0;
/// The lines of the text below the title.
const LINES: f32 = 2.0;
const INK: Color = Color::rgba(255, 255, 255, 0.96);
const BODY_INK: Color = Color::rgba(255, 255, 255, 0.78);
const HOVER_FILL: Color = Color::rgba(255, 255, 255, 0.05);
const CROSS_FILL: Color = Color::rgba(110, 110, 120, 1.0);
const APP_INK: Color = Color::rgba(255, 255, 255, 0.55);
/// The part of the card, from its upper right corner, that takes the pointer itself: the banner
/// has its cross and its menu below it, which are not seen.
const CROSS_AREA: (f32, f32) = (92.0, 48.0);
const CROSS: f32 = 26.0;
const CROSS_GLYPH: f32 = 10.0;
/// Between the cross and the edges of the card.
const CROSS_INSET: f32 = 9.0;
const LOOK_TIMER: usize = 1;
/// How often the pointer is looked at while the card shows: the window does not hear of it.
const LOOK_EVERY: Duration = Duration::from_millis(50);

pub(super) struct View {
    compositor: Compositor,
    log: Rc<Log>,
    scale: f32,
    place: RectPx,
    size: (f32, f32),
    card: Layer,
    /// Shows while the pointer is over the card.
    over: Layer,
    pointed: Spring,
    /// The cross takes the pointer now.
    taking: bool,
    pressed: bool,
    dismissed: bool,
    opening: Spring,
    clock: FrameClock,
    looks: bool,
    dirty: bool,
    lost: bool,
}

impl View {
    pub(super) fn new(
        window: WindowRef,
        card: &Card,
        banner: RectPx,
        monitor: &Monitor,
        log: Rc<Log>,
    ) -> platform::Result<Self> {
        let compositor = Compositor::new(window)?;
        let fonts = Fonts::new()?;
        let scale = monitor.scale();
        let px = |dips: f32| (dips * scale).round();
        let icon = if card.icon.is_some() {
            px(ICON as f32) + px(GAP)
        } else {
            0.0
        };
        let left = px(PAD) + icon;
        let most = px(WIDTH) - left - px(PAD);
        let font = |size: f32, weight| Font {
            family: style::TEXT_FONT,
            size: size * scale,
            weight,
        };
        let notice = &card.notice;
        let mut lines: Vec<(Text, Color)> = Vec::new();
        for (words, size, weight, ink) in [
            (&notice.app, APP_SIZE, 400, APP_INK),
            (&notice.title, TITLE_SIZE, 600, INK),
        ] {
            if !words.is_empty() {
                lines.push((fonts.layout_within(words, font(size, weight), most)?, ink));
            }
        }
        if !notice.body.is_empty() {
            let text = paragraph(&fonts, &notice.body, font(BODY_SIZE, 400), most)?;
            lines.push((text, BODY_INK));
        }
        let high: f32 = lines.iter().map(|(text, _)| text.height.ceil()).sum();
        let inside = high.max(if icon > 0.0 { px(ICON as f32) } else { 0.0 });
        // It covers the banner's own card, which takes the clicks.
        let covered = banner.height() as f32 - 2.0 * px(MARGIN);
        let size = (px(WIDTH), (inside + 2.0 * px(PAD)).max(covered));

        let layer = compositor.create_layer()?;
        let back = compositor.create_layer()?;
        let radius = RADIUS * scale;
        back.set_image(Some(&draw_background(
            &compositor,
            size.0,
            size.1,
            radius,
            LARGE_FILL,
        )?))?;
        layer.add(&back)?;
        if let Some(pixels) = &card.icon {
            let side = px(ICON as f32) as u32;
            let picture = compositor.create_layer()?;
            picture.set_image(Some(&compositor.image_from_pixels(pixels, side, side)?))?;
            let top = ((size.1 - side as f32) / 2.0).round();
            picture.set_transform(Transform::translate(px(PAD), top))?;
            layer.add(&picture)?;
        }
        let mut drawn = Ok(());
        let words = compositor.create_layer()?;
        let mut top = ((size.1 - high) / 2.0).round();
        words.set_image(Some(&compositor.create_image(
            size.0 as u32,
            size.1 as u32,
            |canvas| {
                drawn = lines.iter().try_for_each(|(text, ink)| {
                    canvas.draw_text(text, left, top, *ink)?;
                    top += text.height.ceil();
                    Ok(())
                });
            },
        )?))?;
        drawn?;
        layer.add(&words)?;
        let over = draw_over(&compositor, &fonts, size, scale)?;
        over.set_opacity(0.0)?;
        layer.add(&over)?;
        compositor.root().add(&layer)?;

        // Where the banner's own card has its lower right corner.
        let right = banner.right - px(MARGIN) as i32;
        let bottom = monitor.work.bottom.min(banner.bottom) - px(MARGIN) as i32;
        Ok(Self {
            compositor,
            log,
            scale,
            place: RectPx {
                left: right - size.0 as i32,
                top: bottom - size.1 as i32,
                right,
                // Room to rise from.
                bottom: bottom + (style::RISE * scale).ceil() as i32,
            },
            size,
            card: layer,
            over,
            pointed: Spring::new(0.0, style::CLOSE_SETTLE),
            taking: false,
            pressed: false,
            dismissed: false,
            opening: Spring::new(0.0, style::OPEN_SETTLE),
            clock: FrameClock::default(),
            looks: false,
            dirty: true,
            lost: false,
        })
    }

    pub(super) fn start(&mut self, window: WindowRef) {
        let placed = window.set_bounds(self.place);
        self.checked(placed);
        self.opening.set_target(1.0);
        self.frame(window);
        self.clock.reset();
        window.set_visible(true);
        window.set_timer(LOOK_TIMER, LOOK_EVERY);
    }

    pub(super) fn scale(&self) -> f32 {
        self.scale
    }

    /// Whether it is time to look at the pointer.
    pub(super) fn take_look(&mut self) -> bool {
        std::mem::take(&mut self.looks)
    }

    /// Whether the cross was clicked since the last call.
    pub(super) fn take_dismissed(&mut self) -> bool {
        std::mem::take(&mut self.dismissed)
    }

    /// Tells where the pointer is on the screen. Returns whether it is over the card.
    pub(super) fn point(&mut self, window: WindowRef, at: Option<PointPx>) -> bool {
        let at = at.map(|at| (at.x - self.place.left, at.y - self.place.top));
        let on = at.filter(|&(x, y)| {
            x >= 0 && y >= 0 && (x as f32) < self.size.0 && (y as f32) < self.size.1
        });
        self.pointed.set_target(f32::from(u8::from(on.is_some())));
        let taking = on.is_some_and(|(x, y)| self.is_cross(x as f32, y as f32));
        if taking != self.taking {
            self.taking = taking;
            window.set_click_through(!taking);
        }
        on.is_some()
    }

    fn is_cross(&self, x: f32, y: f32) -> bool {
        x >= self.size.0 - CROSS_AREA.0 * self.scale && y < CROSS_AREA.1 * self.scale
    }

    pub(super) fn close(&mut self, window: WindowRef) {
        if self.opening.target() == 0.0 {
            return;
        }
        window.kill_timer(LOOK_TIMER);
        self.looks = false;
        self.opening.retime(style::CLOSE_SETTLE);
        self.opening.set_target(0.0);
        self.dirty = true;
    }

    pub(super) fn is_closed(&self) -> bool {
        self.lost || (self.opening.target() == 0.0 && self.opening.is_settled() && !self.dirty)
    }

    fn checked(&mut self, result: platform::Result<()>) {
        if let Err(error) = result {
            self.log.warn(format_args!("notification: {error}"));
            self.lost |= error.is_device_lost() || self.compositor.is_lost();
        }
    }

    pub(super) fn frame(&mut self, _: WindowRef) -> bool {
        let still = self.opening.is_settled() && self.pointed.is_settled();
        if self.lost || (!self.dirty && still) {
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
        self.pointed.step(step);
        let drawn = self.draw();
        self.checked(drawn);
        true
    }

    fn draw(&self) -> platform::Result<()> {
        let open = self.opening.value().clamp(0.0, 1.0);
        let rect = RectF {
            left: 0.0,
            top: 0.0,
            right: self.size.0,
            bottom: self.size.1,
        };
        self.card
            .set_transform(unfold::transform(rect, open, self.scale))?;
        self.card.set_opacity(unfold::opacity(open))?;
        self.over
            .set_opacity(self.pointed.value().clamp(0.0, 1.0))?;
        self.compositor.commit()
    }
}

/// A lighter card with the cross in its corner.
fn draw_over(
    compositor: &Compositor,
    fonts: &Fonts,
    size: (f32, f32),
    scale: f32,
) -> platform::Result<Layer> {
    let layer = compositor.create_layer()?;
    let radius = RADIUS * scale;
    layer.set_image(Some(&rounded(
        compositor, size.0, size.1, radius, HOVER_FILL,
    )?))?;
    let side = (CROSS * scale).round();
    let glyph = fonts.layout(
        style::CLOSE_GLYPH,
        Font {
            family: style::ICON_FONT,
            size: CROSS_GLYPH * scale,
            weight: 400,
        },
    )?;
    let mut drawn = Ok(());
    let image = compositor.create_image(side as u32, side as u32, |canvas| {
        let round = RectF {
            left: 0.0,
            top: 0.0,
            right: side,
            bottom: side,
        };
        drawn = canvas
            .fill_round_rect(round, side / 2.0, Paint::Solid(CROSS_FILL))
            .and_then(|()| {
                let (x, y) = ((side - glyph.width) / 2.0, (side - glyph.height) / 2.0);
                canvas.draw_text(&glyph, x.round(), y.round(), INK)
            });
    })?;
    drawn?;
    let cross = compositor.create_layer()?;
    cross.set_image(Some(&image))?;
    let inset = (CROSS_INSET * scale).round();
    cross.set_transform(Transform::translate(size.0 - side - inset, inset))?;
    layer.add(&cross)?;
    Ok(layer)
}

/// As many words as fit on the lines there are.
fn paragraph(fonts: &Fonts, words: &str, font: Font, width: f32) -> platform::Result<Text> {
    let line = fonts.layout("X", font)?.height;
    let fits = |text: &Text| text.height <= line * (LINES + 0.5);
    let whole = fonts.page(words, font, width)?;
    if fits(&whole) {
        return Ok(whole);
    }
    let ends: Vec<usize> = words.char_indices().map(|(at, _)| at).collect();
    // The most characters that fit with the dots after them.
    let (mut fit, mut not) = (0, ends.len());
    while not - fit > 1 {
        let middle = usize::midpoint(fit, not);
        let cut = format!("{}…", words[..ends[middle]].trim_end());
        if fits(&fonts.page(&cut, font, width)?) {
            fit = middle;
        } else {
            not = middle;
        }
    }
    fonts.page(&format!("{}…", words[..ends[fit]].trim_end()), font, width)
}

impl Handler for View {
    fn event(&mut self, window: WindowRef, event: Event) {
        match event {
            Event::Timer(LOOK_TIMER) => self.looks = true,
            Event::ButtonDown(Button::Left, at) => {
                self.pressed = self.is_cross(at.x as f32, at.y as f32);
            }
            Event::ButtonUp(Button::Left, at) => {
                let pressed = std::mem::take(&mut self.pressed);
                self.dismissed |= pressed && self.is_cross(at.x as f32, at.y as f32);
            }
            Event::DisplayChanged | Event::CloseRequested | Event::SessionEnding => {
                self.close(window);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_ends_in_dots_on_its_last_line() {
        let fonts = Fonts::new().unwrap();
        let font = Font {
            family: style::TEXT_FONT,
            size: BODY_SIZE,
            weight: 400,
        };
        let line = fonts.layout("X", font).unwrap().height;
        for words in [
            "short".to_owned(),
            "длинный текст ".repeat(30),
            "я".repeat(300),
        ] {
            let text = paragraph(&fonts, &words, font, 280.0).unwrap();
            assert!(text.height <= line * (LINES + 0.5));
            assert!(text.width <= 280.5);
        }
    }
}
