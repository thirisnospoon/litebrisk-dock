//! The way one window takes the place of others in front of it.

use crate::genie::Rect;

/// Points looked at along each side of a window.
const GRID: usize = 24;
/// How much smaller a window that was wholly covered begins.
const GROWTH: f32 = 0.06;
/// The part of the way after which the window is opaque.
const OPAQUE_AT: f32 = 0.7;
/// Less than this part of a window covered is no change worth showing.
const WORTH_SHOWING: f32 = 0.05;

/// How a window looks as it comes forward.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// About its middle.
    pub scale: f32,
    pub opacity: f32,
}

/// How much of `window` is under `above`, from 0 to 1.
#[must_use]
pub fn covered(window: Rect, above: &[Rect]) -> f32 {
    let along =
        |from: f32, to: f32, at: usize| from + (to - from) * (at as f32 + 0.5) / GRID as f32;
    let hidden = (0..GRID * GRID)
        .filter(|at| {
            let x = along(window.left, window.right, at % GRID);
            let y = along(window.top, window.bottom, at / GRID);
            above
                .iter()
                .any(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        })
        .count();
    hidden as f32 / (GRID * GRID) as f32
}

#[must_use]
pub fn is_worth_showing(covered: f32) -> bool {
    covered >= WORTH_SHOWING
}

/// The window at `progress` of its way, from 0 to 1. The less of it was `covered`, the less it
/// grows: what was seen of it all along would show twice.
#[must_use]
pub fn look(progress: f32, covered: f32) -> Look {
    let progress = progress.clamp(0.0, 1.0);
    let left = (1.0 - progress).powi(3);
    let growth = GROWTH * ((covered - 0.5) * 2.0).clamp(0.0, 1.0);
    let part = (progress / OPAQUE_AT).min(1.0);
    Look {
        scale: 1.0 - growth * left,
        opacity: part * part * (3.0 - 2.0 * part),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn overlapping_windows_are_not_counted_twice() {
        let window = rect(0.0, 0.0, 100.0, 100.0);
        assert_eq!(covered(window, &[]), 0.0);
        assert_eq!(covered(window, &[rect(100.0, 0.0, 200.0, 100.0)]), 0.0);
        let half = rect(-50.0, -50.0, 50.0, 150.0);
        assert_eq!(covered(window, &[half, half]), 0.5);
        assert_eq!(covered(window, &[rect(-1.0, -1.0, 101.0, 101.0)]), 1.0);
    }

    #[test]
    fn a_window_ends_whole_and_in_its_place() {
        for covered in [0.0, 0.3, 1.0] {
            let end = look(1.0, covered);
            assert_eq!((end.scale, end.opacity), (1.0, 1.0));
            assert_eq!(look(0.0, covered).opacity, 0.0);
        }
        assert_eq!(look(0.0, 0.4).scale, 1.0);
        assert!(look(0.0, 1.0).scale < 0.95);
    }

    #[test]
    fn it_never_goes_back() {
        let looks: Vec<Look> = (0..=50).map(|at| look(at as f32 / 50.0, 1.0)).collect();
        assert!(
            looks
                .windows(2)
                .all(|w| w[1].scale >= w[0].scale && w[1].opacity >= w[0].opacity)
        );
    }
}
