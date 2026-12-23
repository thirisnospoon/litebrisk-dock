//! The pieces around the grid: a line of text the user types, the page dots, a message.

use platform::compose::{Image, Layer, Paint, RectF, Transform};
use platform::text::Font;

use super::board::Kit;
use super::look;
use crate::dock::draw::rounded;
use crate::dock::style;

/// The longest line typed; no program or folder name is longer.
const MOST: usize = domain::launchpad::MAX_FOLDER_NAME;

/// A line of text the user edits at its end.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Line(String);

impl Line {
    pub(super) fn new(text: &str) -> Self {
        Self(text.to_owned())
    }

    pub(super) fn text(&self) -> &str {
        &self.0
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether the line changed. It never begins with a space.
    pub(super) fn push(&mut self, c: char) -> bool {
        let fits = self.0.chars().count() < MOST && !(self.0.is_empty() && c.is_whitespace());
        if fits {
            self.0.push(c);
        }
        fits
    }

    pub(super) fn pop(&mut self) -> bool {
        self.0.pop().is_some()
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

/// How a [`Field`] looks.
pub(super) struct FieldLook {
    /// In DIPs.
    pub(super) size: (f32, f32),
    pub(super) font: (f32, u16),
    /// A magnifier on the left, and the text after it; otherwise the text is in the middle.
    pub(super) search: bool,
    pub(super) hint: &'static str,
}

/// Shows a line in a rounded field.
pub(super) struct Field {
    pub(super) layer: Layer,
    look: FieldLook,
}

impl Field {
    pub(super) fn new(kit: &Kit, look: FieldLook) -> platform::Result<Self> {
        Ok(Self {
            layer: kit.compositor.create_layer()?,
            look,
        })
    }

    pub(super) fn rect(&self, kit: &Kit, left: f32, top: f32) -> RectF {
        RectF {
            left,
            top,
            right: left + kit.px(self.look.size.0),
            bottom: top + kit.px(self.look.size.1),
        }
    }

    /// Draws the line. `editing` shows the field around it and a caret after it.
    pub(super) fn draw(&self, kit: &Kit, line: &Line, editing: bool) -> platform::Result<()> {
        let (width, height) = (kit.px(self.look.size.0), kit.px(self.look.size.1));
        let room = kit.px(12.0);
        let glyph = Font {
            family: style::ICON_FONT,
            size: 14.0 * kit.scale,
            weight: 400,
        };
        let glyph = self
            .look
            .search
            .then(|| kit.fonts.layout(look::SEARCH_GLYPH, glyph))
            .transpose()?;
        let start = glyph
            .as_ref()
            .map_or(room, |glyph| room + glyph.width + kit.px(10.0));
        let font = kit.font(self.look.font.0, self.look.font.1);
        let space = width - start - room;
        // The end of a long line stays in view, where the user types.
        let mut shown = line.text();
        let mut text = kit.fonts.layout(shown, font)?;
        while text.width > space {
            let mut rest = shown.chars();
            if rest.next().is_none() {
                break;
            }
            shown = rest.as_str();
            text = kit.fonts.layout(shown, font)?;
        }
        let hint = kit.fonts.layout_within(self.look.hint, font, space)?;
        let (words, color) = if line.is_empty() {
            (&hint, style::DAY_COLOR)
        } else {
            (&text, style::TEXT_COLOR)
        };
        let left = if self.look.search {
            start
        } else {
            ((width - words.width) / 2.0).round()
        };
        let mut drawn = Ok(());
        let image = kit
            .compositor
            .create_image(width as u32, height as u32, |canvas| {
                drawn = (|| {
                    let edge = RectF {
                        left: 0.5,
                        top: 0.5,
                        right: width - 0.5,
                        bottom: height - 0.5,
                    };
                    if editing || self.look.search {
                        let radius = 10.0 * kit.scale;
                        canvas.fill_round_rect(edge, radius, Paint::Solid(look::FIELD_FILL))?;
                        canvas.stroke_round_rect(
                            edge,
                            radius,
                            1.0,
                            Paint::Solid(look::FIELD_EDGE),
                        )?;
                    }
                    if let Some(glyph) = &glyph {
                        let top = ((height - glyph.height) / 2.0).round();
                        canvas.draw_text(glyph, room, top, style::DAY_COLOR)?;
                    }
                    let top = ((height - words.height) / 2.0).round();
                    canvas.draw_text(words, left, top, color)?;
                    if editing {
                        let at = if line.is_empty() {
                            left - kit.px(2.0)
                        } else {
                            left + words.width + kit.px(1.0)
                        };
                        let caret = RectF {
                            left: at.round(),
                            top,
                            right: at.round() + kit.scale.round().max(1.0),
                            bottom: top + words.height,
                        };
                        canvas.fill_round_rect(caret, 0.0, Paint::Solid(style::TEXT_COLOR))?;
                    }
                    Ok(())
                })();
            })?;
        drawn?;
        self.layer.set_image(Some(&image))
    }
}

/// One dot a page, the current one bright; nothing for a single page.
pub(super) struct Dots {
    pub(super) layer: Layer,
    dots: Vec<Layer>,
    image: Image,
    /// The middle of the row.
    middle: (f32, f32),
}

impl Dots {
    pub(super) fn new(kit: &Kit, middle: (f32, f32)) -> platform::Result<Self> {
        let edge = kit.px(look::DOT);
        Ok(Self {
            layer: kit.compositor.create_layer()?,
            dots: Vec::new(),
            image: rounded(&kit.compositor, edge, edge, edge / 2.0, style::TEXT_COLOR)?,
            middle,
        })
    }

    pub(super) fn show(&mut self, kit: &Kit, page: usize, pages: usize) -> platform::Result<()> {
        let count = if pages > 1 { pages } else { 0 };
        if count != self.dots.len() {
            self.layer.clear()?;
            self.dots.clear();
            for index in 0..count {
                let dot = kit.compositor.create_layer()?;
                dot.set_image(Some(&self.image))?;
                let edge = self.image.width() as f32;
                dot.set_transform(Transform::translate(
                    (self.left(kit, index, count) - edge / 2.0).round(),
                    (self.middle.1 - edge / 2.0).round(),
                ))?;
                self.layer.add(&dot)?;
                self.dots.push(dot);
            }
        }
        for (index, dot) in self.dots.iter().enumerate() {
            dot.set_opacity(if index == page {
                1.0
            } else {
                look::DOT_OPACITY
            })?;
        }
        Ok(())
    }

    /// The middle of a dot.
    fn left(&self, kit: &Kit, index: usize, count: usize) -> f32 {
        let step = look::DOT_STEP * kit.scale;
        self.middle.0 + (index as f32 - (count as f32 - 1.0) / 2.0) * step
    }

    pub(super) fn at(&self, kit: &Kit, x: f32, y: f32) -> Option<usize> {
        let reach = look::DOT_STEP * kit.scale / 2.0;
        let count = self.dots.len();
        ((y - self.middle.1).abs() <= reach)
            .then(|| (0..count).find(|dot| (x - self.left(kit, *dot, count)).abs() <= reach))
            .flatten()
    }
}

/// A line in the middle of the screen when there is nothing else to show.
pub(super) fn message(kit: &Kit, text: &str) -> platform::Result<Image> {
    let text = kit.fonts.layout(text, kit.font(15.0, 400))?;
    let mut drawn = Ok(());
    let image = kit.compositor.create_image(
        text.width.ceil() as u32 + 2,
        text.height.ceil() as u32,
        |canvas| drawn = canvas.draw_text(&text, 1.0, 0.0, style::DAY_COLOR),
    )?;
    drawn.map(|()| image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_bounded_and_does_not_begin_with_a_space() {
        let mut line = Line::default();
        assert!(!line.push(' '));
        assert!(line.push('a') && line.push(' ') && line.push('ж'));
        assert_eq!(line.text(), "a ж");
        assert!(line.pop());
        assert_eq!(line.text(), "a ");
        while line.push('x') {}
        assert_eq!(line.text().chars().count(), MOST);
        line.clear();
        assert!(!line.pop());
    }
}
