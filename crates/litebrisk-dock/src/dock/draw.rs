//! Shapes the dock and the launchpad are drawn from.

use platform::compose::{Color, Compositor, Image, Paint, RectF};

use super::style;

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
