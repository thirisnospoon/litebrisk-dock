//! The card's window: the picture, the device's name and its charge.

use std::rc::Rc;
use std::time::Duration;

use domain::arrival::{self, Way};
use domain::clock::FrameClock;
use domain::devices::{Charges, airpods_case};
use domain::spring::Spring;
use platform::compose::{Color, Compositor, Layer, Paint, RectF, Transform};
use platform::monitor::Monitor;
use platform::text::{Font, Fonts, Text};
use platform::window::{Event, Handler, WindowRef};
use platform::{RectPx, minimizing};
use store::Log;

use super::super::draw::{LARGE_FILL, draw_background};
use super::super::{style, unfold};
use super::picture::{self, Picture};
use super::{Card, Change};

/// The card is lower for a device that leaves: it has no charge to show.
const WIDTH: f32 = 320.0;
const HEIGHT: f32 = 368.0;
const LOW_HEIGHT: f32 = 330.0;
const RADIUS: f32 = 32.0;
/// Where the picture, the name, the word below it and the charge begin.
const PICTURE_TOP: f32 = 22.0;
const NAME_TOP: f32 = 252.0;
const WORD_TOP: f32 = 284.0;
const CHARGE_TOP: f32 = 294.0;
const SIDE: f32 = 24.0;
const NAME_SIZE: f32 = 18.0;
const WORD_SIZE: f32 = 13.0;
const NAME_INK: Color = Color::rgba(255, 255, 255, 0.96);
const WORD_INK: Color = Color::rgba(255, 255, 255, 0.55);
const NUMBER_INK: Color = Color::rgba(255, 255, 255, 0.90);
const TRACK: Color = Color::rgba(255, 255, 255, 0.14);
const CHARGE: Color = Color::rgba(76, 217, 100, 1.0);
const LOW: Color = Color::rgba(255, 105, 97, 1.0);
/// From this many percent down a charge is low.
const LOW_FROM: u8 = 20;
/// The charge of one part: its name, the number below it, and a line filled as far as the charge.
const COLUMN: (f32, f32) = (88.0, 48.0);
const LABEL_SIZE: f32 = 12.0;
const NUMBER_SIZE: f32 = 16.0;
const NUMBER_TOP: f32 = 18.0;
const BAR: (f32, f32) = (44.0, 3.0);
const BAR_TOP: f32 = 45.0;
/// How long the card stays, and how long after the charge became known.
const LINGER: Duration = Duration::from_millis(3800);
/// AirPods stay longer: their charge takes some seconds to be heard.
const LINGER_FOR_CHARGE: Duration = Duration::from_millis(6000);
const LINGER_ON: Duration = Duration::from_millis(3000);
const LEAVE_TIMER: usize = 1;

pub(super) struct View {
    compositor: Compositor,
    fonts: Fonts,
    log: Rc<Log>,
    monitor: Monitor,
    scale: f32,
    height: f32,
    address: u64,
    way: Way,

    card: Layer,
    picture: Picture,
    name: Layer,
    /// The line below the name, and the one it had before.
    line: Layer,
    line_before: Layer,

    opening: Spring,
    /// From the line before to the one now.
    turning: Spring,
    /// Since the card opened.
    at: Duration,
    clock: FrameClock,
    dirty: bool,
    lost: bool,
}

impl View {
    pub(super) fn new(
        window: WindowRef,
        card: &Card,
        monitor: Monitor,
        log: Rc<Log>,
    ) -> platform::Result<Self> {
        let compositor = Compositor::new(window)?;
        let fonts = Fonts::new()?;
        let scale = monitor.scale();
        let height = match card.way {
            Way::Arrives => HEIGHT,
            Way::Leaves => LOW_HEIGHT,
        };
        let device = &card.device;
        let layer = compositor.create_layer()?;
        let back = compositor.create_layer()?;
        back.set_image(Some(&draw_background(
            &compositor,
            (WIDTH * scale).round(),
            (height * scale).round(),
            RADIUS * scale,
            LARGE_FILL,
        )?))?;
        let stage = compositor.create_layer()?;
        stage.set_transform(Transform::translate(
            ((WIDTH - picture::SIZE.0) / 2.0 * scale).round(),
            (PICTURE_TOP * scale).round(),
        ))?;
        let case = device
            .product
            .and_then(|(vendor, product)| airpods_case(vendor, product));
        let picture = Picture::new(&compositor, &fonts, &stage, device.kind, case, scale)?;
        let view = Self {
            name: compositor.create_layer()?,
            line: compositor.create_layer()?,
            line_before: compositor.create_layer()?,
            opening: Spring::new(0.0, style::OPEN_SETTLE),
            turning: Spring::new(1.0, style::SWITCH_SETTLE),
            at: Duration::ZERO,
            clock: FrameClock::default(),
            dirty: true,
            lost: false,
            compositor,
            fonts,
            log,
            monitor,
            scale,
            height,
            address: card.address,
            way: card.way,
            card: layer,
            picture,
        };
        for layer in [&back, &stage, &view.name, &view.line_before, &view.line] {
            view.card.add(layer)?;
        }
        view.compositor.root().add(&view.card)?;
        view.draw_name(&device.name)?;
        match (card.way, device.battery) {
            (Way::Leaves, _) => view.draw_words("Disconnected")?,
            (Way::Arrives, Some(percent)) => view.draw_charges(&[("", percent)])?,
            (Way::Arrives, None) => view.draw_words("Connected")?,
        }
        Ok(view)
    }

    pub(super) fn start(&mut self, window: WindowRef) {
        if !minimizing::is_motion_wanted() {
            self.at = arrival::LENGTH;
        }
        self.opening.set_target(1.0);
        let bounds = self.monitor.bounds;
        let size = |size: f32| (size * self.scale).round() as i32;
        let left = bounds.left + (bounds.width() - size(WIDTH)) / 2;
        let top = bounds.top + (bounds.height() - size(self.height)) / 2;
        let placed = window.set_bounds(RectPx {
            left,
            top,
            right: left + size(WIDTH),
            // Room to rise from.
            bottom: top + size(self.height) + (style::RISE * self.scale).ceil() as i32,
        });
        self.checked(placed);
        self.frame();
        self.clock.reset();
        window.set_visible(true);
        let linger = match (self.way, &self.picture) {
            (Way::Arrives, Picture::Earphones(_)) => LINGER_FOR_CHARGE,
            _ => LINGER,
        };
        window.set_timer(LEAVE_TIMER, linger);
    }

    /// Shows what became known about the device, if this is its card.
    pub(super) fn change(&mut self, window: WindowRef, address: u64, change: Change) {
        if self.address != address
            || self.way == Way::Leaves
            || self.lost
            || self.opening.target() == 0.0
        {
            return;
        }
        std::mem::swap(&mut self.line, &mut self.line_before);
        let drawn = match change {
            Change::Battery(percent) => self.draw_charges(&[("", percent)]),
            Change::Charges(Charges { left, right, case }) => {
                let parts: Vec<_> = [("Left", left), ("Right", right), ("Case", case)]
                    .into_iter()
                    .filter_map(|(name, percent)| Some((name, percent?)))
                    .collect();
                self.draw_charges(&parts)
            }
        };
        self.checked(drawn);
        self.turning = Spring::new(0.0, style::SWITCH_SETTLE);
        self.turning.set_target(1.0);
        self.dirty = true;
        window.set_timer(LEAVE_TIMER, LINGER_ON);
    }

    pub(super) fn close(&mut self, window: WindowRef) {
        window.kill_timer(LEAVE_TIMER);
        self.opening.retime(style::CLOSE_SETTLE);
        self.opening.set_target(0.0);
        self.dirty = true;
    }

    pub(super) fn is_for(&self, address: u64) -> bool {
        self.address == address
    }

    pub(super) fn is_closed(&self) -> bool {
        self.lost || (self.opening.target() == 0.0 && self.opening.is_settled() && !self.dirty)
    }

    fn checked(&mut self, result: platform::Result<()>) {
        if let Err(error) = result {
            self.log.warn(format_args!("bluetooth: {error}"));
            self.lost |= error.is_device_lost() || self.compositor.is_lost();
        }
    }

    fn font(&self, size: f32, weight: u16) -> Font {
        Font {
            family: style::TEXT_FONT,
            size: size * self.scale,
            weight,
        }
    }

    fn draw_name(&self, name: &str) -> platform::Result<()> {
        let width = (WIDTH - 2.0 * SIDE) * self.scale;
        let text = self
            .fonts
            .layout_within(name, self.font(NAME_SIZE, 600), width)?;
        self.draw_text(&self.name, &text, NAME_INK)?;
        self.place(&self.name, text.width, NAME_TOP)
    }

    fn draw_words(&self, words: &str) -> platform::Result<()> {
        let text = self.fonts.layout(words, self.font(WORD_SIZE, 400))?;
        self.draw_text(&self.line, &text, WORD_INK)?;
        self.place(&self.line, text.width, WORD_TOP)
    }

    fn draw_text(&self, layer: &Layer, text: &Text, ink: Color) -> platform::Result<()> {
        let mut drawn = Ok(());
        let (width, height) = (text.width.ceil().max(1.0), text.height.ceil().max(1.0));
        let image = self
            .compositor
            .create_image(width as u32, height as u32, |canvas| {
                drawn = canvas.draw_text(text, 0.0, 0.0, ink);
            })?;
        drawn?;
        layer.set_image(Some(&image))
    }

    /// A column for each part, by its name; the device itself has none.
    fn draw_charges(&self, parts: &[(&str, u8)]) -> platform::Result<()> {
        let texts = parts
            .iter()
            .map(|&(name, percent)| {
                // AirPods round down to tens.
                let number = if percent == 0 {
                    "<10%".to_owned()
                } else {
                    format!("{percent}%")
                };
                Ok((
                    self.fonts.layout(name, self.font(LABEL_SIZE, 400))?,
                    self.fonts.layout(&number, self.font(NUMBER_SIZE, 600))?,
                    percent,
                ))
            })
            .collect::<platform::Result<Vec<_>>>()?;
        let scale = self.scale;
        let column = (COLUMN.0 * scale).round();
        let width = column * parts.len() as f32;
        let mut drawn = Ok(());
        let image =
            self.compositor.create_image(
                width.max(1.0) as u32,
                (COLUMN.1 * scale).ceil() as u32,
                |canvas| {
                    drawn = texts.iter().enumerate().try_for_each(
                        |(index, (name, number, percent))| {
                            let middle = column * (index as f32 + 0.5);
                            let left = |width: f32| (middle - width / 2.0).round();
                            canvas.draw_text(name, left(name.width), 0.0, WORD_INK)?;
                            let top = (NUMBER_TOP * scale).round();
                            canvas.draw_text(number, left(number.width), top, NUMBER_INK)?;
                            let high = (BAR.1 * scale).round();
                            let track = RectF {
                                left: left(BAR.0 * scale),
                                top: (BAR_TOP * scale).round(),
                                right: left(BAR.0 * scale) + (BAR.0 * scale).round(),
                                bottom: (BAR_TOP * scale).round() + high,
                            };
                            canvas.fill_round_rect(track, high / 2.0, Paint::Solid(TRACK))?;
                            let filled = (track.right - track.left) * f32::from(*percent) / 100.0;
                            let bar = RectF {
                                right: track.left + filled.max(high),
                                ..track
                            };
                            let color = if *percent <= LOW_FROM { LOW } else { CHARGE };
                            canvas.fill_round_rect(bar, high / 2.0, Paint::Solid(color))
                        },
                    );
                },
            )?;
        drawn?;
        self.line.set_image(Some(&image))?;
        // Without a name the number moves up.
        let named = parts.iter().any(|(name, _)| !name.is_empty());
        let top = if named {
            CHARGE_TOP
        } else {
            CHARGE_TOP - NUMBER_TOP / 2.0
        };
        self.place(&self.line, width, top)
    }

    /// Centres something `width` pixels wide.
    fn place(&self, layer: &Layer, width: f32, top: f32) -> platform::Result<()> {
        layer.set_transform(Transform::translate(
            ((WIDTH * self.scale - width) / 2.0).round(),
            (top * self.scale).round(),
        ))
    }

    pub(super) fn frame(&mut self) -> bool {
        let settled =
            self.opening.is_settled() && self.turning.is_settled() && self.at >= arrival::LENGTH;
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
        self.at = (self.at + step).min(arrival::LENGTH);
        self.opening.step(step);
        self.turning.step(step);
        let drawn = self.draw();
        self.checked(drawn);
        true
    }

    fn draw(&self) -> platform::Result<()> {
        let open = self.opening.value().clamp(0.0, 1.0);
        let rect = RectF {
            left: 0.0,
            top: 0.0,
            right: (WIDTH * self.scale).round(),
            bottom: (self.height * self.scale).round(),
        };
        self.card
            .set_transform(unfold::transform(rect, open, self.scale))?;
        self.card.set_opacity(unfold::opacity(open))?;
        self.picture.show(self.way, self.at)?;
        let text = arrival::text(self.at);
        let turned = self.turning.value().clamp(0.0, 1.0);
        self.name.set_opacity(text)?;
        self.line.set_opacity(text * turned)?;
        self.line_before.set_opacity(text * (1.0 - turned))?;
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
            self.close(window);
        }
    }
}
