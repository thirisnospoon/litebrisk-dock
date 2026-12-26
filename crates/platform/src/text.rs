//! Text laid out with DirectWrite, drawn into an image with [`crate::compose::Canvas::draw_text`].

use windows::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_EMERGENCY_BREAK,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextLayout,
};
use windows::core::{HSTRING, w};

use crate::Result;
use crate::error::Context;

/// The longest text laid out, in UTF-16 units; longer text is cut.
const MAX_TEXT: usize = 1024;

/// The font, its size in pixels and its weight (400 regular, 600 semibold).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Font {
    pub family: &'static str,
    pub size: f32,
    pub weight: u16,
}

/// Lays out text. Device independent: one for the life of the process.
#[derive(Debug)]
pub struct Fonts {
    factory: IDWriteFactory,
}

impl Fonts {
    pub fn new() -> Result<Self> {
        // SAFETY: the shared factory is thread-safe and reference counted.
        let factory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
            .context("create the text factory")?;
        Ok(Self { factory })
    }

    /// `text` on one line in `font`, measured.
    pub fn layout(&self, text: &str, font: Font) -> Result<Text> {
        self.layout_within(text, font, f32::INFINITY)
    }

    /// `text` on one line at most `width` pixels wide; what does not fit ends in an ellipsis.
    pub fn layout_within(&self, text: &str, font: Font, width: f32) -> Result<Text> {
        // SAFETY: plain calls on the live factory with strings that outlive them; the user's
        // locale is used for shaping.
        let format = unsafe {
            self.factory.CreateTextFormat(
                &HSTRING::from(font.family),
                None,
                DWRITE_FONT_WEIGHT(i32::from(font.weight)),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font.size,
                w!(""),
            )
        }
        .context("choose a font")?;
        let units: Vec<u16> = text.encode_utf16().take(MAX_TEXT).collect();
        // SAFETY: as above; the layout copies the text.
        let layout = unsafe {
            self.factory
                .CreateTextLayout(&units, &format, 10_000.0, 1_000.0)
        }
        .context("lay out text")?;
        // SAFETY: a plain call on the new layout.
        unsafe { layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP) }.context("lay out text")?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a valid out pointer.
        unsafe { layout.GetMetrics(&mut metrics) }.context("measure text")?;
        if metrics.widthIncludingTrailingWhitespace > width {
            // SAFETY: plain calls on the live factory and layout; the layout keeps the sign.
            let sign = unsafe { self.factory.CreateEllipsisTrimmingSign(&format) }
                .context("shorten text")?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            // SAFETY: as above.
            unsafe { layout.SetTrimming(&trimming, &sign) }.context("shorten text")?;
            // SAFETY: as above.
            unsafe { layout.SetMaxWidth(width.max(0.0)) }.context("shorten text")?;
            // SAFETY: `metrics` is a valid out pointer.
            unsafe { layout.GetMetrics(&mut metrics) }.context("measure text")?;
        }
        Ok(Text {
            layout,
            width: metrics.widthIncludingTrailingWhitespace,
            height: metrics.height,
        })
    }
}

/// A line of text ready to draw, and its size in pixels.
#[derive(Debug, Clone)]
pub struct Text {
    pub(crate) layout: IDWriteTextLayout,
    pub width: f32,
    pub height: f32,
}

impl Fonts {
    /// `text` with all its lines, long ones broken to be at most `width` pixels wide.
    pub fn page(&self, text: &str, font: Font, width: f32) -> Result<Text> {
        const LAY_OUT: &str = "lay out a page of text";
        // SAFETY: plain calls on the live factory with strings that outlive them.
        let format = unsafe {
            self.factory.CreateTextFormat(
                &HSTRING::from(font.family),
                None,
                DWRITE_FONT_WEIGHT(i32::from(font.weight)),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font.size,
                w!(""),
            )
        }
        .context(LAY_OUT)?;
        let units: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: as above; the layout copies the text.
        let layout = unsafe {
            self.factory
                .CreateTextLayout(&units, &format, width, f32::MAX)
        }
        .context(LAY_OUT)?;
        // Words longer than a line are broken as well.
        // SAFETY: a plain call on the new layout.
        unsafe { layout.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK) }.context(LAY_OUT)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a valid out pointer.
        unsafe { layout.GetMetrics(&mut metrics) }.context(LAY_OUT)?;
        Ok(Text {
            layout,
            width: metrics.width,
            height: metrics.height,
        })
    }
}

/// Text in the code page Windows uses for programs without Unicode.
#[must_use]
pub fn from_ansi(bytes: &[u8]) -> String {
    // SAFETY: without a buffer the call only counts.
    let length = unsafe { MultiByteToWideChar(CP_ACP, Default::default(), bytes, None) };
    let mut units = vec![0; usize::try_from(length).unwrap_or(0)];
    // SAFETY: the buffer is writable for its length.
    unsafe { MultiByteToWideChar(CP_ACP, Default::default(), bytes, Some(&mut units)) };
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UI: Font = Font {
        family: "Segoe UI Variable Text",
        size: 12.0,
        weight: 400,
    };

    #[test]
    fn longer_text_is_wider() {
        let fonts = Fonts::new().unwrap();
        let short = fonts.layout("12:00", UI).unwrap();
        let long = fonts.layout("12:00:00 PM", UI).unwrap();
        assert!(long.width > short.width && short.width > 0.0);
        assert!(short.height >= 12.0);
    }

    #[test]
    fn long_text_is_shortened_to_the_width() {
        let fonts = Fonts::new().unwrap();
        let name = "A program with a very long name";
        let whole = fonts.layout(name, UI).unwrap();
        let short = fonts.layout_within(name, UI, 60.0).unwrap();
        assert!(short.width <= 60.0 && short.width > 20.0, "{}", short.width);
        assert_eq!(short.height, whole.height);
        assert_eq!(
            fonts.layout_within(name, UI, 1000.0).unwrap().width,
            whole.width
        );
    }

    #[test]
    fn empty_and_huge_text_are_laid_out() {
        let fonts = Fonts::new().unwrap();
        assert_eq!(fonts.layout("", UI).unwrap().width, 0.0);
        assert!(fonts.layout(&"x".repeat(100_000), UI).is_ok());
    }
}
