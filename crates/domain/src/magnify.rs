//! Where each icon is and how big it is while the pointer is over the dock.
//!
//! All lengths are in device-independent pixels along the dock's axis, with 0 at the centre
//! of the dock at rest.
//!
//! Each icon grows with its resting distance from the pointer, along a raised-cosine curve that
//! is 1 under the pointer and 0 at `reach` slots away. Growing icons push their neighbours
//! apart, and the whole row is shifted so that the spot under the pointer stays under the
//! pointer: the icon being pointed at does not slide away while the pointer moves, which is
//! what makes the magnification feel attached to the hand.

/// Sizes that define the dock, in DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// Icon edge at rest.
    pub icon: f32,
    /// Space between two icons.
    pub gap: f32,
    /// Space between the outer icons and the background's ends.
    pub padding: f32,
    /// Icon edge under the pointer, as a multiple of `icon`. At least 1.
    pub max_scale: f32,
    /// How many slots away from the pointer an icon still grows. More than 0.
    pub reach: f32,
    /// Room before the last icon, in slots, that sets it apart from the others; 0 for none.
    pub apart: f32,
}

impl Metrics {
    /// Distance from one icon's centre to the next at rest.
    #[must_use]
    pub fn pitch(&self) -> f32 {
        self.icon + self.gap
    }

    /// Width of the dock's background at rest.
    #[must_use]
    pub fn rest_width(&self, count: usize) -> f32 {
        if count == 0 {
            return 2.0 * self.padding;
        }
        2.0 * self.padding
            + count as f32 * self.icon
            + (count - 1) as f32 * self.gap
            + self.apart * self.pitch()
    }

    /// The farthest any part of the dock reaches from its resting centre while magnified,
    /// whatever the pointer does. The window that holds the dock is at least twice this wide.
    #[must_use]
    pub fn max_half_width(&self, count: usize) -> f32 {
        // At most `2 * reach + 1` icons grow at once, each by at most `icon * (max_scale - 1)`,
        // and the shift that keeps the pointer's spot in place moves the row by no more than
        // the total growth.
        let growing = (2.0 * self.reach.ceil() + 1.0).min(count as f32);
        let growth = growing * self.icon * (self.max_scale - 1.0);
        self.rest_width(count) / 2.0 + growth
    }

    /// The tallest icon.
    #[must_use]
    pub fn max_icon(&self) -> f32 {
        self.icon * self.max_scale
    }
}

/// One icon in a laid-out frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    pub center: f32,
    /// Edge of the square icon.
    pub size: f32,
}

/// The whole row in a laid-out frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub slots: Vec<Slot>,
    /// Left and right end of the background.
    pub left: f32,
    pub right: f32,
}

/// The pointer's influence on a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hover {
    /// The pointer's position along the dock.
    pub pointer: f32,
    /// How far magnification has come in, from 0 (none) to 1 (full). Animated on enter and
    /// leave so the dock grows and shrinks instead of jumping.
    pub amount: f32,
}

/// A piece of the row, with the room it takes in slots: 1 for an icon at rest, less while its
/// place opens or closes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cell {
    Icon(f32),
    /// Empty room.
    Gap(f32),
}

/// Lays out `cells` into `out`, one slot per icon, reusing its allocation.
pub fn layout(
    metrics: &Metrics,
    cells: impl Iterator<Item = Cell> + Clone,
    hover: Option<Hover>,
    out: &mut Layout,
) {
    out.slots.clear();
    let pitch = metrics.pitch();
    let slots: f32 = cells
        .clone()
        .map(|(Cell::Icon(room) | Cell::Gap(room))| room)
        .sum();
    if slots <= 0.0 {
        out.left = -metrics.padding;
        out.right = metrics.padding;
        return;
    }
    // A slot is an icon with half a gap on each side, so slots tile the row without holes and
    // the pointer is always in exactly one slot, or before the first, or after the last.
    let start = -slots * pitch / 2.0;

    let amount = hover.map_or(0.0, |h| h.amount.clamp(0.0, 1.0));
    let growth = (metrics.max_scale.max(1.0) - 1.0) * amount;
    let reach = metrics.reach.max(f32::EPSILON) * pitch;
    let pointer = hover.filter(|_| growth > 0.0).map(|h| h.pointer);

    // Where the cell starts in the resting row and in the magnified one.
    let mut rest = start;
    let mut cursor = start;
    // Where the pointer, a position in the resting row, lands in the magnified one: the same
    // fraction of the same cell. Before the row the distance to its start is kept.
    let mut pointed = pointer;
    for cell in cells {
        let (rest_width, width) = match cell {
            Cell::Gap(room) => (room * pitch, room * pitch),
            Cell::Icon(room) => {
                let rest_width = room * pitch;
                let rest_center = rest + rest_width / 2.0;
                let scale = pointer.map_or(1.0, |pointer| {
                    1.0 + growth * falloff((pointer - rest_center).abs() / reach)
                });
                let size = metrics.icon * scale;
                let width = room * (size + metrics.gap);
                out.slots.push(Slot {
                    center: cursor + width / 2.0,
                    size,
                });
                (rest_width, width)
            }
        };
        if let Some(pointer) = pointer
            && pointer >= rest
        {
            let into = pointer - rest;
            pointed = Some(if into < rest_width {
                cursor + into / rest_width * width
            } else {
                // Past this cell; the next one, if any, corrects it.
                cursor + width + (into - rest_width)
            });
        }
        rest += rest_width;
        cursor += width;
    }

    let shift = match (pointer, pointed) {
        (Some(pointer), Some(pointed)) => pointer - pointed,
        _ => 0.0,
    };
    for slot in &mut out.slots {
        slot.center += shift;
    }
    out.left = start + metrics.gap / 2.0 - metrics.padding + shift;
    out.right = cursor - metrics.gap / 2.0 + metrics.padding + shift;
}

/// 1 at distance 0, falling smoothly to 0 at distance 1 and staying there, with zero slope at
/// both ends so icons do not start or stop growing with a kink.
fn falloff(distance: f32) -> f32 {
    if distance >= 1.0 {
        0.0
    } else {
        0.5 * (1.0 + (std::f32::consts::PI * distance).cos())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const METRICS: Metrics = Metrics {
        icon: 48.0,
        gap: 6.0,
        padding: 8.0,
        max_scale: 1.75,
        reach: 2.5,
        apart: 0.0,
    };

    fn laid_out(count: usize, hover: Option<Hover>) -> Layout {
        let mut out = Layout::default();
        layout(
            &METRICS,
            std::iter::repeat_n(Cell::Icon(1.0), count),
            hover,
            &mut out,
        );
        out
    }

    fn full(pointer: f32) -> Option<Hover> {
        Some(Hover {
            pointer,
            amount: 1.0,
        })
    }

    #[test]
    fn at_rest_the_row_is_centred_and_evenly_spaced() {
        let out = laid_out(3, None);
        assert_eq!(out.slots.len(), 3);
        assert!(out.slots.iter().all(|s| s.size == 48.0));
        assert!((out.slots[1].center).abs() < 1e-4);
        assert!((out.slots[2].center - out.slots[1].center - METRICS.pitch()).abs() < 1e-4);
        assert!((out.right - out.left - METRICS.rest_width(3)).abs() < 1e-4);
        assert!((out.left + out.right).abs() < 1e-4);
    }

    #[test]
    fn an_empty_dock_is_just_its_padding() {
        let out = laid_out(0, full(0.0));
        assert!(out.slots.is_empty());
        assert_eq!(out.right - out.left, 2.0 * METRICS.padding);
    }

    #[test]
    fn the_icon_under_the_pointer_is_the_largest() {
        let rest = laid_out(7, None);
        let out = laid_out(7, full(rest.slots[3].center));
        assert!((out.slots[3].size - METRICS.max_icon()).abs() < 1e-3);
        for (i, slot) in out.slots.iter().enumerate() {
            assert!(slot.size <= out.slots[3].size, "slot {i}");
        }
    }

    #[test]
    fn icons_beyond_reach_keep_their_size() {
        let rest = laid_out(9, None);
        let out = laid_out(9, full(rest.slots[0].center));
        assert_eq!(out.slots[8].size, METRICS.icon);
    }

    #[test]
    fn the_spot_under_the_pointer_stays_under_the_pointer() {
        let rest = laid_out(7, None);
        let pointer = rest.slots[2].center + 10.0;
        let out = laid_out(7, full(pointer));
        // 10 DIPs right of the centre of a 48 DIP slot at rest is the same fraction of the
        // magnified slot, which must still be under the pointer.
        let fraction = 10.0 / METRICS.pitch();
        let slot = out.slots[2];
        let magnified = slot.center + fraction * (slot.size + METRICS.gap);
        assert!(
            (magnified - pointer).abs() < 1e-3,
            "{magnified} vs {pointer}"
        );
    }

    #[test]
    fn moving_the_pointer_moves_the_icons_continuously() {
        let rest = laid_out(7, None);
        let start = rest.slots[0].center - METRICS.pitch();
        let end = rest.slots[6].center + METRICS.pitch();
        let mut previous = laid_out(7, full(start));
        let steps = 2000;
        for step in 1..=steps {
            let pointer = start + (end - start) * step as f32 / steps as f32;
            let out = laid_out(7, full(pointer));
            for (a, b) in previous.slots.iter().zip(&out.slots) {
                assert!((a.center - b.center).abs() < 1.0, "jump at {pointer}");
                assert!((a.size - b.size).abs() < 1.0, "jump at {pointer}");
            }
            previous = out;
        }
    }

    #[test]
    fn icons_never_overlap() {
        let rest = laid_out(12, None);
        for pointer in (-400..400).map(|p| p as f32) {
            let out = laid_out(12, full(pointer));
            for pair in out.slots.windows(2) {
                let gap =
                    (pair[1].center - pair[1].size / 2.0) - (pair[0].center + pair[0].size / 2.0);
                assert!(gap >= METRICS.gap - 1e-3, "pointer {pointer}: gap {gap}");
            }
        }
        assert_eq!(rest.slots.len(), 12);
    }

    #[test]
    fn the_dock_stays_inside_its_maximum_width() {
        for count in [1, 2, 5, 12, 30] {
            let limit = METRICS.max_half_width(count);
            for pointer in (-1200..1200).step_by(3).map(|p| p as f32) {
                let out = laid_out(count, full(pointer));
                assert!(
                    out.left >= -limit - 1e-3,
                    "{count} icons, pointer {pointer}"
                );
                assert!(
                    out.right <= limit + 1e-3,
                    "{count} icons, pointer {pointer}"
                );
            }
        }
    }

    #[test]
    fn an_open_place_keeps_the_spot_under_the_pointer_too() {
        let cells = [
            Cell::Icon(1.0),
            Cell::Gap(0.6),
            Cell::Icon(1.0),
            Cell::Icon(0.4),
        ];
        let mut previous: Option<Layout> = None;
        for pointer in (-150..150).map(|p| p as f32) {
            let mut out = Layout::default();
            layout(&METRICS, cells.into_iter(), full(pointer), &mut out);
            assert_eq!(out.slots.len(), 3);
            if let Some(previous) = previous {
                for (a, b) in previous.slots.iter().zip(&out.slots) {
                    assert!((a.center - b.center).abs() < 3.0, "jump at {pointer}");
                }
            }
            previous = Some(out);
        }
    }

    #[test]
    fn half_way_in_is_between_rest_and_full() {
        let rest = laid_out(5, None);
        let pointer = rest.slots[2].center;
        let half = laid_out(
            5,
            Some(Hover {
                pointer,
                amount: 0.5,
            }),
        );
        let expected = METRICS.icon * (1.0 + (METRICS.max_scale - 1.0) * 0.5);
        assert!((half.slots[2].size - expected).abs() < 1e-3);
    }

    #[test]
    fn zero_amount_is_the_resting_layout() {
        let rest = laid_out(5, None);
        let none = laid_out(
            5,
            Some(Hover {
                pointer: 33.0,
                amount: 0.0,
            }),
        );
        assert_eq!(rest, none);
    }
}
