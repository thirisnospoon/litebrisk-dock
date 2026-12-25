//! The way a window goes into its icon. Backwards it is the way out.

/// A rectangle on the screen, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// The window's sides bend towards the icon, and the window slides down between them.
    Pour,
    /// The window shrinks in its own proportions and leans a little, its bottom edge ahead.
    Shrink,
}

/// A level line across the window's picture and where it is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    /// How far down the picture it is, as a part of its height.
    pub part: f32,
    pub y: f32,
    pub left: f32,
    pub right: f32,
}

/// The slices of a poured window. Each has straight sides; for a window as high as a 4K screen
/// they are within a pixel of the curve.
const SLICES: usize = 48;
/// The part of the way during which the sides take the shape of the curve.
const BEND: f32 = 0.5;
/// When the window begins to slide, as a part of the way.
const SLIDE: f32 = 0.12;
/// The width of the narrow end, as a part of the icon's: icons do not fill their square.
const NECK: f32 = 0.7;
/// How much narrower than the upper edge the lower one of a shrinking window is half way, as a
/// part of the width. More of it and text visibly leans.
const LEAN: f32 = 0.12;

impl Style {
    /// How many slices the window's picture is shown in.
    #[must_use]
    pub fn slices(self) -> usize {
        match self {
            Self::Pour => SLICES,
            Self::Shrink => 1,
        }
    }

    /// The window at `progress` of its way from `window` into the middle of `icon`, as the lines
    /// between its slices, from the top edge to the bottom one. Lines at the same `part` have
    /// nothing between them: that much of the window is in the icon.
    #[must_use]
    pub fn lines(self, window: Rect, icon: Rect, progress: f32) -> Vec<Line> {
        let progress = progress.clamp(0.0, 1.0);
        match self {
            Self::Pour => pour(window, icon, progress),
            Self::Shrink => shrink(window, icon, progress).into(),
        }
    }

    /// How much of the window is seen at `progress`, from 1 to 0.
    #[must_use]
    pub fn opacity(self, progress: f32) -> f32 {
        // From here on it is nearly as small as its icon, or nearly all in it.
        let fade = match self {
            Self::Pour => 0.9,
            Self::Shrink => 0.72,
        };
        1.0 - ((progress - fade) / (1.0 - fade)).clamp(0.0, 1.0)
    }
}

/// Every line moves down by the same way, so nothing is squeezed or stretched in height; only
/// the width changes with the place on the screen.
fn pour(window: Rect, icon: Rect, progress: f32) -> Vec<Line> {
    let height = (window.bottom - window.top).max(1.0);
    let bend = ease(progress / BEND);
    let end = f32::midpoint(icon.top, icon.bottom);
    // What is below this has gone into the icon. A window may reach below its icon at first.
    let last = mix(window.bottom.max(end), end, bend);
    let moved = (end - window.top) * ease((progress - SLIDE) / (1.0 - SLIDE));
    let middle = f32::midpoint(icon.left, icon.right);
    let neck = (icon.right - icon.left) * NECK / 2.0;
    let down = (icon.top - window.top).max(1.0);
    let side = |from: f32, to: f32, y: f32| mix(from, to, bend * ease((y - window.top) / down));
    (0..=SLICES)
        .map(|at| {
            let part = at as f32 / SLICES as f32;
            let whole = window.top + part * height + moved;
            let y = whole.min(last);
            let part = if whole > last {
                ((last - window.top - moved) / height).clamp(0.0, 1.0)
            } else {
                part
            };
            Line {
                part,
                y,
                left: side(window.left, middle - neck, y),
                right: side(window.right, middle + neck, y),
            }
        })
        .collect()
}

fn shrink(window: Rect, icon: Rect, progress: f32) -> [Line; 2] {
    let gone = ease(progress);
    let (width, height) = (window.right - window.left, window.bottom - window.top);
    // As large as fits into the icon without a change of its proportions.
    let smallest = ((icon.right - icon.left) / width.max(1.0))
        .min((icon.bottom - icon.top) / height.max(1.0))
        .min(1.0);
    let scale = mix(1.0, smallest, gone);
    let middle = |from: (f32, f32), to: (f32, f32)| {
        mix(
            f32::midpoint(from.0, from.1),
            f32::midpoint(to.0, to.1),
            gone,
        )
    };
    let x = middle((window.left, window.right), (icon.left, icon.right));
    let y = middle((window.top, window.bottom), (icon.top, icon.bottom));
    let (half_width, half_height) = (width * scale / 2.0, height * scale / 2.0);
    let lean = half_width * LEAN * 4.0 * gone * (1.0 - gone);
    [
        Line {
            part: 0.0,
            y: y - half_height,
            left: x - half_width,
            right: x + half_width,
        },
        Line {
            part: 1.0,
            y: y + half_height,
            left: x - half_width + lean,
            right: x + half_width - lean,
        },
    ]
}

fn mix(from: f32, to: f32, amount: f32) -> f32 {
    from + (to - from) * amount
}

/// Slow at both ends.
fn ease(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = Rect {
        left: 200.0,
        top: 100.0,
        right: 1400.0,
        bottom: 900.0,
    };
    const ICON: Rect = Rect {
        left: 930.0,
        top: 1020.0,
        right: 980.0,
        bottom: 1070.0,
    };
    const STYLES: [Style; 2] = [Style::Pour, Style::Shrink];

    fn width(line: &Line) -> f32 {
        line.right - line.left
    }

    #[test]
    fn it_begins_as_the_window() {
        for style in STYLES {
            let lines = style.lines(WINDOW, ICON, 0.0);
            assert_eq!(lines.len(), style.slices() + 1);
            for line in &lines {
                assert_eq!((line.left, line.right), (WINDOW.left, WINDOW.right));
                assert!((line.y - (WINDOW.top + line.part * 800.0)).abs() < 0.01);
            }
            assert_eq!((lines[0].part, lines[style.slices()].part), (0.0, 1.0));
            assert_eq!((style.opacity(0.0), style.opacity(0.5)), (1.0, 1.0));
            assert_eq!(style.opacity(1.0), 0.0);
        }
    }

    #[test]
    fn it_ends_inside_the_icon() {
        for style in STYLES {
            for line in style.lines(WINDOW, ICON, 1.0) {
                assert!(line.y >= ICON.top && line.y <= ICON.bottom);
                assert!(line.left > ICON.left - 0.01 && line.right < ICON.right + 0.01);
            }
        }
        let lines = Style::Pour.lines(WINDOW, ICON, 1.0);
        assert!(lines.iter().all(|line| line.part == 0.0));
    }

    #[test]
    fn a_poured_window_keeps_its_height() {
        for step in 0..=100 {
            let lines = Style::Pour.lines(WINDOW, ICON, step as f32 / 100.0);
            for pair in lines.windows(2) {
                let (shown, of) = (pair[1].y - pair[0].y, pair[1].part - pair[0].part);
                assert!(of >= 0.0);
                assert!((shown - of * 800.0).abs() < 0.01);
            }
        }
    }

    #[test]
    fn the_sides_of_a_poured_window_are_one_curve() {
        for step in 0..=100 {
            let lines = Style::Pour.lines(WINDOW, ICON, step as f32 / 100.0);
            assert!(lines.iter().all(|line| width(line) > 0.0));
            for three in lines.windows(3) {
                assert!(width(&three[1]) <= width(&three[0]) + 0.01);
                let slope = |a: &Line, b: &Line| (b.left - a.left) / (b.y - a.y);
                // Not where the icon cuts a slice short.
                if three[2].y - three[1].y > 8.0 {
                    let turn = slope(&three[1], &three[2]) - slope(&three[0], &three[1]);
                    assert!(turn.abs() < 0.12, "{turn} at {step}");
                }
            }
        }
    }

    #[test]
    fn a_window_that_reaches_below_its_icon_is_whole_at_first() {
        let full = Rect {
            bottom: 1080.0,
            ..WINDOW
        };
        let lines = Style::Pour.lines(full, ICON, 0.0);
        assert_eq!(lines[SLICES].y, 1080.0);
        assert_eq!(lines[SLICES].part, 1.0);
    }

    #[test]
    fn a_shrinking_window_keeps_its_proportions_but_for_the_lean() {
        for step in 0..=100 {
            let lines = Style::Shrink.lines(WINDOW, ICON, step as f32 / 100.0);
            let height = lines[1].y - lines[0].y;
            assert!((width(&lines[0]) / height - 1.5).abs() < 0.01);
            assert!(width(&lines[1]) <= width(&lines[0]) + 0.01);
            assert!(width(&lines[1]) >= width(&lines[0]) * (1.0 - LEAN) - 0.01);
        }
    }
}
