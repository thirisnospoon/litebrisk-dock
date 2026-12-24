//! Shapes the dock and the launchpad are drawn from.

use platform::compose::{Color, Compositor, Image, Layer, Paint, RectF, Transform};

use super::style;

/// The fill of a panel in the middle of the screen: over text as often as not, so less shows
/// through than through a menu.
pub(super) const LARGE_FILL: (Color, Color) = (
    Color::rgba(46, 46, 52, 0.985),
    Color::rgba(34, 34, 40, 0.99),
);
const FRAME_FILL: Color = Color::rgba(255, 255, 255, 0.16);
const FRAME_LINE: Color = Color::rgba(255, 255, 255, 0.30);

pub(super) fn rounded(
    compositor: &Compositor,
    width: f32,
    height: f32,
    radius: f32,
    color: Color,
) -> platform::Result<Image> {
    let (width, height) = (width.max(1.0), height.max(1.0));
    let mut drawn = Ok(());
    let image = compositor.create_image(width as u32, height as u32, |canvas| {
        let rect = RectF {
            left: 0.0,
            top: 0.0,
            right: width,
            bottom: height,
        };
        drawn = canvas.fill_round_rect(rect, radius, Paint::Solid(color));
    })?;
    drawn.map(|()| image)
}

/// A rounded rectangle filled with the vertical gradient `fill` (top, bottom), with a light
/// inner edge on top for depth and a dark outline that keeps it visible on light wallpapers.
pub(super) fn draw_background(
    compositor: &Compositor,
    width: f32,
    height: f32,
    radius: f32,
    (top, bottom): (Color, Color),
) -> platform::Result<Image> {
    let mut failure = None;
    let image = compositor.create_image(width as u32, height as u32, |canvas| {
        let outer = RectF {
            left: 0.5,
            top: 0.5,
            right: width - 0.5,
            bottom: height - 0.5,
        };
        let inner = RectF {
            left: 1.5,
            top: 1.5,
            right: width - 1.5,
            bottom: height - 1.5,
        };
        let steps = [
            canvas.fill_round_rect(outer, radius, Paint::Vertical { top, bottom }),
            canvas.stroke_round_rect(
                inner,
                radius - 1.0,
                1.0,
                Paint::Vertical {
                    top: style::HIGHLIGHT,
                    bottom: platform::compose::Color {
                        a: 0.04,
                        ..style::HIGHLIGHT
                    },
                },
            ),
            canvas.stroke_round_rect(outer, radius, 1.0, Paint::Solid(style::OUTLINE)),
        ];
        failure = steps.into_iter().find_map(Result::err);
    })?;
    match failure {
        Some(error) => Err(error),
        None => Ok(image),
    }
}

/// The rounded frame around what is selected. Its ends keep their shape while its width
/// changes.
pub(super) struct Frame {
    layer: Layer,
    parts: [Layer; 3],
    /// The width of the image, and of each end in it, in pixels.
    width: f32,
    cap: f32,
}

impl Frame {
    pub(super) fn new(compositor: &Compositor) -> platform::Result<Self> {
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

    pub(super) fn draw(
        &mut self,
        compositor: &Compositor,
        height: f32,
        radius: f32,
    ) -> platform::Result<()> {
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

    pub(super) fn layer(&self) -> &Layer {
        &self.layer
    }

    pub(super) fn place(&self, left: f32, right: f32, top: f32) -> platform::Result<()> {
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
