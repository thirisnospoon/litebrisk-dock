//! The pictures on the card, drawn from round shapes: AirPods that rise out of their case, a
//! mouse, or a sign, with waves around them.

use std::time::Duration;

use domain::arrival::{self, Way};
use domain::devices::{Case, Kind};
use platform::compose::{Canvas, Color, Compositor, Image, Layer, Paint, RectF, Transform};
use platform::text::{Font, Fonts};

use super::super::draw::rounded;
use super::super::style;

/// The part of the card a picture has.
pub(super) const SIZE: (f32, f32) = (300.0, 214.0);

const WHITE: Color = Color::rgba(250, 250, 252, 1.0);
const SHADE: Color = Color::rgba(206, 208, 216, 1.0);
const LINE: Color = Color::rgba(120, 122, 134, 0.55);
const DARK: Color = Color::rgba(52, 53, 60, 1.0);
const GREEN: Color = Color::rgba(76, 217, 100, 1.0);

/// An earphone: the size of its stem and where that begins, its head, and how far the middle of the
/// head is from the stem's axis.
const STEM: (f32, f32) = (12.0, 68.0);
const STEM_TOP: f32 = 12.0;
const HEAD: f32 = 34.0;
const REACH: f32 = 11.0;
/// The opening in the head: its size, how far it is from the middle, and how much further round it
/// is than the head, in radians.
const GRILLE: (f32, f32) = (9.0, 15.0);
const GRILLE_AT: f32 = 13.5;
const GRILLE_ROUND: f32 = 0.6;
/// How far the stems are from the middle of the picture.
const ASIDE: f32 = 32.0;
/// How far above the case's edge the earphones end up: just over the open lid.
const RISE: f32 = 107.0;
/// How far below its edge the case surely hides what is in it.
const HIDDEN: f32 = 30.0;

pub(super) enum Picture {
    Earphones(Earphones),
    Mouse(Mouse),
    Sign(Sign),
}

impl Picture {
    pub(super) fn new(
        compositor: &Compositor,
        fonts: &Fonts,
        into: &Layer,
        kind: Kind,
        case: Option<Case>,
        scale: f32,
    ) -> platform::Result<Self> {
        Ok(match (case, kind) {
            (Some(case), _) => Self::Earphones(Earphones::new(compositor, into, case, scale)?),
            (None, Kind::Mouse) => Self::Mouse(Mouse::new(compositor, into, scale)?),
            (None, _) => Self::Sign(Sign::new(compositor, fonts, into, kind, scale)?),
        })
    }

    pub(super) fn show(&self, way: Way, at: Duration) -> platform::Result<()> {
        match self {
            Self::Earphones(earphones) => earphones.show(way, at),
            Self::Mouse(mouse) => mouse.show(way, at),
            Self::Sign(sign) => sign.show(way, at),
        }
    }
}

pub(super) struct Earphones {
    /// Where the lid is joined to the case, and the size of the case, in the card's units.
    seam: f32,
    width: f32,
    lid: f32,
    scale: f32,
    /// What shows of the lid while it is closed, and once it leans back.
    front: Layer,
    inside: Layer,
    left: Earphone,
    right: Earphone,
}

impl Earphones {
    fn new(
        compositor: &Compositor,
        into: &Layer,
        case: Case,
        scale: f32,
    ) -> platform::Result<Self> {
        let (width, height, lid, radius) = match case {
            Case::Tall => (104.0, 118.0, 36.0, 34.0),
            Case::Wide => (134.0, 104.0, 36.0, 40.0),
        };
        let seam = SIZE.1 - 6.0 - (height - lid);
        let whole = RectF {
            left: 0.0,
            top: 0.0,
            right: width,
            bottom: height,
        };
        let part = |top: f32, bottom: f32, inside: bool| {
            draw(compositor, (width, bottom - top), scale, |pen| {
                let shape = RectF {
                    top: whole.top - top,
                    bottom: whole.bottom - top,
                    ..whole
                };
                if inside {
                    pen.fill(shape, radius, (SHADE, Color::rgba(150, 152, 163, 1.0)))?;
                    return pen.fill(inset(shape, 5.0), radius - 5.0, (DARK, DARK));
                }
                pen.fill(shape, radius, (WHITE, SHADE))?;
                pen.stroke(shape, radius, LINE)
            })
        };
        let layer = |image: &Image| {
            let layer = compositor.create_layer()?;
            layer.set_image(Some(image))?;
            into.add(&layer)?;
            Ok::<_, platform::Error>(layer)
        };
        let inside = layer(&part(0.0, lid, true)?)?;
        // The dark opening, behind the earphones.
        let opening = layer(&draw(compositor, (width - 10.0, 14.0), scale, |pen| {
            let rect = RectF {
                left: 0.0,
                top: 0.0,
                right: width - 10.0,
                bottom: 14.0,
            };
            pen.fill(rect, 6.0, (DARK, DARK))
        })?)?;
        let place = |layer: &Layer, x: f32, y: f32| {
            layer.set_transform(Transform::translate(
                (x * scale).round(),
                (y * scale).round(),
            ))
        };
        place(&opening, (SIZE.0 - width) / 2.0 + 5.0, seam - 5.0)?;
        let left = Earphone::new(compositor, into, scale)?;
        let right = Earphone::new(compositor, into, scale)?;
        let body = layer(&part(lid, height, false)?)?;
        place(&body, (SIZE.0 - width) / 2.0, seam)?;
        let light = layer(&rounded(
            compositor,
            4.0 * scale,
            4.0 * scale,
            2.0 * scale,
            GREEN,
        )?)?;
        place(&light, SIZE.0 / 2.0 - 2.0, seam + 16.0)?;
        let front = layer(&part(0.0, lid, false)?)?;
        Ok(Self {
            seam,
            width,
            lid,
            scale,
            front,
            inside,
            left,
            right,
        })
    }

    fn show(&self, way: Way, at: Duration) -> platform::Result<()> {
        // Seen from the front, a lid that turns back gets lower, is edge-on for a moment, and
        // then shows its inside.
        let high = way.lid(at).cos();
        let lid = |layer: &Layer, high: f32| {
            layer.set_opacity(if high > 0.0 { 1.0 } else { 0.0 })?;
            layer.set_transform(Transform {
                scale_x: 1.0,
                scale_y: high.max(0.01),
                x: ((SIZE.0 - self.width) / 2.0 * self.scale).round(),
                y: (self.seam - self.lid * high.max(0.0)) * self.scale,
            })
        };
        lid(&self.front, high)?;
        lid(&self.inside, -high * 1.6)?;
        for (earphone, second) in [(&self.left, false), (&self.right, true)] {
            let hidden = self.seam + 4.0;
            let top = hidden + (self.seam - RISE - hidden) * way.rise(at, second);
            // What is still in the case must not show below it.
            let visible = self.seam + HIDDEN - top;
            earphone.show(top, visible, way.turn(at, second), second)?;
        }
        Ok(())
    }
}

/// An earphone that can turn around its stem. The stem and the head are round and look the same from
/// all sides, so only their places change, and the opening gets narrower towards the edge.
struct Earphone {
    whole: Layer,
    head: Layer,
    grille: Layer,
    scale: f32,
}

impl Earphone {
    fn new(compositor: &Compositor, into: &Layer, scale: f32) -> platform::Result<Self> {
        let rect = |(right, bottom): (f32, f32)| RectF {
            left: 0.0,
            top: 0.0,
            right,
            bottom,
        };
        let stem = draw(compositor, STEM, scale, |pen| {
            pen.fill(rect(STEM), STEM.0 / 2.0, (WHITE, SHADE))?;
            let foot = RectF {
                left: 2.0,
                top: STEM.1 - 4.5,
                right: STEM.0 - 2.0,
                bottom: STEM.1 - 1.0,
            };
            pen.fill(foot, 1.7, (LINE, LINE))
        })?;
        let head = draw(compositor, (HEAD, HEAD), scale, |pen| {
            pen.fill(rect((HEAD, HEAD)), HEAD / 2.0, (WHITE, SHADE))?;
            pen.stroke(rect((HEAD, HEAD)), HEAD / 2.0, LINE)
        })?;
        let grille = draw(compositor, GRILLE, scale, |pen| {
            pen.fill(rect(GRILLE), GRILLE.0 / 2.0, (DARK, DARK))
        })?;
        let whole = compositor.create_layer()?;
        into.add(&whole)?;
        let layer = |image: &Image| {
            let layer = compositor.create_layer()?;
            layer.set_image(Some(image))?;
            whole.add(&layer)?;
            Ok::<_, platform::Error>(layer)
        };
        let stem = layer(&stem)?;
        stem.set_transform(Transform::translate(
            -STEM.0 / 2.0 * scale,
            STEM_TOP * scale,
        ))?;
        Ok(Self {
            head: layer(&head)?,
            grille: layer(&grille)?,
            whole,
            scale,
        })
    }

    /// Shows it at `top` with its upper `visible` part, turned by `angle` from pointing outwards.
    fn show(&self, top: f32, visible: f32, angle: f32, right: bool) -> platform::Result<()> {
        let scale = self.scale;
        let outwards = if right { 1.0 } else { -1.0 };
        let axis = SIZE.0 / 2.0 + outwards * ASIDE;
        self.whole.set_clip(Some(RectF {
            left: -2.0 * HEAD * scale,
            top: 0.0,
            right: 2.0 * HEAD * scale,
            bottom: visible.max(0.0) * scale,
        }))?;
        self.whole
            .set_transform(Transform::translate(axis * scale, top * scale))?;
        let head = outwards * REACH * angle.cos();
        self.head
            .set_transform(Transform::translate((head - HEAD / 2.0) * scale, 0.0))?;
        // On the far side of the head it is not seen.
        let round = angle + GRILLE_ROUND;
        let wide = round.sin().max(0.0);
        let middle = head + outwards * GRILLE_AT * round.cos();
        self.grille.set_opacity((wide * 4.0).min(1.0))?;
        self.grille.set_transform(Transform {
            scale_x: wide.max(0.01),
            scale_y: 1.0,
            x: (middle - GRILLE.0 * wide / 2.0) * scale,
            y: (HEAD - GRILLE.1) / 2.0 * scale,
        })
    }
}

/// Rings that go out from the middle of the picture.
struct Waves {
    rings: Vec<Layer>,
    scale: f32,
}

/// The size of a wave at its end.
const WAVE: f32 = 210.0;

impl Waves {
    fn new(compositor: &Compositor, into: &Layer, scale: f32) -> platform::Result<Self> {
        let ring = draw(compositor, (WAVE, WAVE), scale, |pen| {
            pen.stroke(
                circle(WAVE),
                WAVE / 2.0 - 1.0,
                Color::rgba(255, 255, 255, 0.55),
            )
        })?;
        let mut rings = Vec::new();
        for _ in 0..arrival::WAVES {
            let wave = compositor.create_layer()?;
            wave.set_image(Some(&ring))?;
            into.add(&wave)?;
            rings.push(wave);
        }
        Ok(Self { rings, scale })
    }

    fn show(&self, way: Way, at: Duration) -> platform::Result<()> {
        for (number, ring) in self.rings.iter().enumerate() {
            let (gone, shown) = way.wave(at, number);
            let size = (DISC + (WAVE - DISC) * gone) / WAVE;
            ring.set_opacity(shown)?;
            ring.set_transform(centred((WAVE, WAVE), size, self.scale))?;
        }
        Ok(())
    }
}

/// A mouse seen from above, with a wheel that rolls.
pub(super) struct Mouse {
    whole: Layer,
    ridges: Layer,
    waves: Waves,
    scale: f32,
}

const MOUSE: (f32, f32) = (88.0, 144.0);
/// Where the buttons end.
const BUTTONS: f32 = 64.0;
/// The slot of the wheel and where it begins, and how far the ridges of the wheel are apart.
const SLOT: (f32, f32) = (12.0, 30.0);
const SLOT_TOP: f32 = 20.0;
const RIDGE: f32 = 5.0;
/// How many ridges pass by as the wheel rolls.
const ROLLED: f32 = 9.0;
/// How far below its place the mouse sets off.
const GLIDE: f32 = 56.0;

impl Mouse {
    fn new(compositor: &Compositor, into: &Layer, scale: f32) -> platform::Result<Self> {
        let waves = Waves::new(compositor, into, scale)?;
        let rect = |left: f32, top: f32, right: f32, bottom: f32| RectF {
            left,
            top,
            right,
            bottom,
        };
        let middle = MOUSE.0 / 2.0;
        let body = draw(compositor, MOUSE, scale, |pen| {
            let shape = rect(0.0, 0.0, MOUSE.0, MOUSE.1);
            pen.fill(shape, middle, (WHITE, SHADE))?;
            pen.stroke(shape, middle, LINE)?;
            pen.fill(
                rect(1.0, BUTTONS, MOUSE.0 - 1.0, BUTTONS + 1.0),
                0.0,
                (LINE, LINE),
            )?;
            pen.fill(
                rect(middle - 0.5, 1.0, middle + 0.5, BUTTONS),
                0.0,
                (LINE, LINE),
            )?;
            let light = rect(middle - 2.0, BUTTONS + 12.0, middle + 2.0, BUTTONS + 16.0);
            pen.fill(light, 2.0, (GREEN, GREEN))?;
            let left = middle - SLOT.0 / 2.0;
            let slot = rect(left, SLOT_TOP, left + SLOT.0, SLOT_TOP + SLOT.1);
            pen.fill(slot, SLOT.0 / 2.0, (DARK, DARK))
        })?;
        // One ridge more than fits, for where they start again.
        let wheel = (SLOT.0 - 5.0, SLOT.1 - 5.0);
        let ridges = draw(compositor, (wheel.0, wheel.1 + RIDGE), scale, |pen| {
            let mut top = 0.0;
            while top < wheel.1 + RIDGE {
                let ridge = rect(0.0, top + 1.0, wheel.0, top + RIDGE - 1.0);
                pen.fill(ridge, 1.2, (SHADE, SHADE))?;
                top += RIDGE;
            }
            Ok(())
        })?;
        let whole = compositor.create_layer()?;
        whole.set_image(Some(&body))?;
        into.add(&whole)?;
        let window = compositor.create_layer()?;
        window.set_transform(Transform::translate(
            (middle - wheel.0 / 2.0) * scale,
            (SLOT_TOP + 2.5) * scale,
        ))?;
        let seen = rect(0.0, 0.0, wheel.0 * scale, wheel.1 * scale);
        compositor.clip_round(&window, seen, wheel.0 / 2.0 * scale)?;
        whole.add(&window)?;
        let layer = compositor.create_layer()?;
        layer.set_image(Some(&ridges))?;
        window.add(&layer)?;
        Ok(Self {
            whole,
            ridges: layer,
            waves,
            scale,
        })
    }

    fn show(&self, way: Way, at: Duration) -> platform::Result<()> {
        self.waves.show(way, at)?;
        let there = way.sign(at);
        self.whole.set_opacity(way.light(at))?;
        let mut place = centred(MOUSE, 0.85 + 0.15 * there, self.scale);
        place.y += GLIDE * (1.0 - there) * self.scale;
        self.whole.set_transform(place)?;
        let rolled = (way.roll(at) * ROLLED).fract() * RIDGE;
        self.ridges
            .set_transform(Transform::translate(0.0, (rolled - RIDGE) * self.scale))
    }
}

pub(super) struct Sign {
    glyph: Layer,
    waves: Waves,
    scale: f32,
}

const DISC: f32 = 104.0;
const DISC_FILL: (Color, Color) = (
    Color::rgba(255, 255, 255, 0.20),
    Color::rgba(255, 255, 255, 0.10),
);

impl Sign {
    fn new(
        compositor: &Compositor,
        fonts: &Fonts,
        into: &Layer,
        kind: Kind,
        scale: f32,
    ) -> platform::Result<Self> {
        let waves = Waves::new(compositor, into, scale)?;
        let text = fonts.layout(
            glyph_of(kind),
            Font {
                family: style::ICON_FONT,
                size: 46.0 * scale,
                weight: 400,
            },
        )?;
        let disc = draw(compositor, (DISC, DISC), scale, |pen| {
            pen.fill(circle(DISC), DISC / 2.0 - 1.0, DISC_FILL)?;
            pen.stroke(circle(DISC), DISC / 2.0 - 1.0, style::HIGHLIGHT)?;
            let middle = |size: f32| ((DISC * scale - size) / 2.0).round();
            pen.canvas
                .draw_text(&text, middle(text.width), middle(text.height), WHITE)
        })?;
        let glyph = compositor.create_layer()?;
        glyph.set_image(Some(&disc))?;
        into.add(&glyph)?;
        Ok(Self {
            glyph,
            waves,
            scale,
        })
    }

    fn show(&self, way: Way, at: Duration) -> platform::Result<()> {
        self.waves.show(way, at)?;
        let size = way.sign(at);
        self.glyph.set_opacity(way.light(at))?;
        self.glyph
            .set_transform(centred((DISC, DISC), 0.6 + 0.4 * size, self.scale))
    }
}

/// Something of a size in the middle of the picture, `size` times that.
fn centred((width, height): (f32, f32), size: f32, scale: f32) -> Transform {
    Transform {
        scale_x: size,
        scale_y: size,
        x: (SIZE.0 - width * size) / 2.0 * scale,
        y: (SIZE.1 - height * size) / 2.0 * scale,
    }
}

fn circle(size: f32) -> RectF {
    RectF {
        left: 1.0,
        top: 1.0,
        right: size - 1.0,
        bottom: size - 1.0,
    }
}

/// From Segoe Fluent Icons.
fn glyph_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Headphones => "\u{E7F6}",
        Kind::Speaker => "\u{E7F5}",
        Kind::Keyboard => "\u{E92E}",
        Kind::Gamepad => "\u{E7FC}",
        Kind::Phone => "\u{E8EA}",
        Kind::Computer => "\u{E7F8}",
        // A mouse has a picture of its own.
        Kind::Mouse | Kind::Other => "\u{E702}",
    }
}

/// Draws in the card's units.
struct Pen<'a, 'b> {
    canvas: &'a mut Canvas<'b>,
    scale: f32,
}

impl Pen<'_, '_> {
    /// `fill` is the colour above and below.
    fn fill(
        &mut self,
        rect: RectF,
        radius: f32,
        (top, bottom): (Color, Color),
    ) -> platform::Result<()> {
        let (rect, radius) = (self.pixels(rect), radius * self.scale);
        self.canvas
            .fill_round_rect(rect, radius, Paint::Vertical { top, bottom })
    }

    fn stroke(&mut self, rect: RectF, radius: f32, color: Color) -> platform::Result<()> {
        let rect = inset(self.pixels(rect), 0.5);
        self.canvas
            .stroke_round_rect(rect, radius * self.scale - 0.5, 1.0, Paint::Solid(color))
    }

    fn pixels(&self, rect: RectF) -> RectF {
        RectF {
            left: rect.left * self.scale,
            top: rect.top * self.scale,
            right: rect.right * self.scale,
            bottom: rect.bottom * self.scale,
        }
    }
}

fn inset(rect: RectF, by: f32) -> RectF {
    RectF {
        left: rect.left + by,
        top: rect.top + by,
        right: rect.right - by,
        bottom: rect.bottom - by,
    }
}

fn draw(
    compositor: &Compositor,
    (width, height): (f32, f32),
    scale: f32,
    paint: impl FnOnce(&mut Pen<'_, '_>) -> platform::Result<()>,
) -> platform::Result<Image> {
    let mut drawn = Ok(());
    let pixels = |size: f32| (size * scale).ceil().max(1.0) as u32;
    let image = compositor.create_image(pixels(width), pixels(height), |canvas| {
        drawn = paint(&mut Pen { canvas, scale });
    })?;
    drawn.map(|()| image)
}
