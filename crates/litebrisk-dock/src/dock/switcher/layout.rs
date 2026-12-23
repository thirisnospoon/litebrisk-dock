//! Where the pictures go, in DIPs from the panel's top-left corner.

use platform::compose::RectF;

pub(super) const PADDING: f32 = 14.0;
/// Around a picture, inside what lights up when it is selected.
const INSET: f32 = 10.0;
/// The program's icon under its picture.
pub(super) const ICON: f32 = 24.0;
const ICON_ROW: f32 = 34.0;
/// The line with the selected window's title.
pub(super) const TITLE: f32 = 34.0;
/// Heights of a picture, the largest that fits is taken.
const HEIGHTS: [f32; 6] = [200.0, 170.0, 140.0, 115.0, 92.0, 74.0];
/// A picture's width, in heights: a narrow window still has room, a wide one leaves some.
const WIDTHS: (f32, f32) = (0.7, 2.0);
/// How much of the monitor the panel takes at most.
const SHARE: (f32, f32) = (0.9, 0.84);
const MIN_WIDTH: f32 = 280.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Card {
    /// What lights up and takes the click.
    pub(super) rect: RectF,
    pub(super) picture: RectF,
    /// The middle of the icon.
    pub(super) icon: (f32, f32),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Layout {
    pub(super) cards: Vec<Card>,
    pub(super) size: (f32, f32),
}

/// Lays out a picture for each window, given its size, on a monitor of size `room`. Windows
/// that do not fit are left out from the end.
pub(super) fn arrange(windows: &[(f32, f32)], room: (f32, f32)) -> Layout {
    let most = (room.0 * SHARE.0, room.1 * SHARE.1);
    let fits = |height: f32| {
        let layout = lay_out(windows, height, most.0);
        (layout.size.1 <= most.1).then_some(layout)
    };
    if let Some(layout) = HEIGHTS.into_iter().find_map(fits) {
        return layout;
    }
    let smallest = HEIGHTS[HEIGHTS.len() - 1];
    let mut count = windows.len();
    loop {
        count = count.saturating_sub(1);
        let layout = lay_out(&windows[..count], smallest, most.0);
        if count <= 1 || layout.size.1 <= most.1 {
            return layout;
        }
    }
}

fn lay_out(windows: &[(f32, f32)], height: f32, most: f32) -> Layout {
    let widths: Vec<f32> = windows
        .iter()
        .map(|&(w, h)| height * (w / h.max(1.0)).clamp(WIDTHS.0, WIDTHS.1) + 2.0 * INSET)
        .collect();
    let mut rows: Vec<(usize, f32)> = Vec::new();
    for width in &widths {
        match rows.last_mut() {
            Some((count, taken)) if *taken + width <= most - 2.0 * PADDING => {
                *count += 1;
                *taken += width;
            }
            _ => rows.push((1, *width)),
        }
    }
    let widest = rows.iter().map(|row| row.1).fold(0.0, f32::max);
    let panel = (widest + 2.0 * PADDING).max(MIN_WIDTH);
    let tall = height + 2.0 * INSET + ICON_ROW;
    let mut cards = Vec::with_capacity(windows.len());
    let mut top = PADDING;
    for (count, taken) in rows {
        let mut left = (panel - taken) / 2.0;
        for _ in 0..count {
            let (window, width) = (windows[cards.len()], widths[cards.len()]);
            let rect = RectF {
                left,
                top,
                right: left + width,
                bottom: top + tall,
            };
            cards.push(Card {
                rect,
                picture: fitted(window, (width - 2.0 * INSET, height), &rect),
                icon: (
                    left + width / 2.0,
                    rect.bottom - INSET / 2.0 - ICON_ROW / 2.0,
                ),
            });
            left += width;
        }
        top += tall;
    }
    Layout {
        cards,
        size: (panel, top + TITLE + PADDING / 2.0),
    }
}

/// The window's proportions in the middle of the room for its picture.
fn fitted(window: (f32, f32), room: (f32, f32), card: &RectF) -> RectF {
    let (w, h) = (window.0.max(1.0), window.1.max(1.0));
    let scale = (room.0 / w).min(room.1 / h);
    let (w, h) = (w * scale, h * scale);
    let left = card.left + INSET + (room.0 - w) / 2.0;
    let top = card.top + INSET + (room.1 - h) / 2.0;
    RectF {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

impl Layout {
    pub(super) fn card_at(&self, x: f32, y: f32) -> Option<usize> {
        self.cards.iter().position(|card| {
            let r = card.rect;
            x >= r.left && x < r.right && y >= r.top && y < r.bottom
        })
    }

    /// The nearest card in the row above or below, or `from` itself in the last one.
    pub(super) fn vertical(&self, from: usize, down: bool) -> usize {
        let Some(start) = self.cards.get(from).map(|card| card.rect) else {
            return from;
        };
        let edge = if down { start.bottom } else { start.top };
        let center = |rect: &RectF| (rect.left + rect.right) / 2.0;
        self.cards
            .iter()
            .enumerate()
            .filter(|(_, card)| {
                let facing = if down {
                    card.rect.top
                } else {
                    card.rect.bottom
                };
                (facing - edge).abs() < 1.0
            })
            .min_by(|(_, a), (_, b)| {
                let off = |card: &Card| (center(&card.rect) - center(&start)).abs();
                off(a).total_cmp(&off(b))
            })
            .map_or(from, |(index, _)| index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: (f32, f32) = (1536.0, 864.0);

    fn inside(inner: &RectF, outer: &RectF) -> bool {
        inner.left >= outer.left - 0.01
            && inner.top >= outer.top - 0.01
            && inner.right <= outer.right + 0.01
            && inner.bottom <= outer.bottom + 0.01
    }

    #[test]
    fn everything_fits_and_nothing_overlaps() {
        for count in [1, 2, 5, 9, 16, 30, 90] {
            let windows: Vec<(f32, f32)> = (0..count)
                .map(|i| [(1920.0, 1080.0), (500.0, 900.0), (3000.0, 200.0)][i % 3])
                .collect();
            let layout = arrange(&windows, ROOM);
            assert!(layout.size.0 <= ROOM.0 && layout.size.1 <= ROOM.1);
            assert!(!layout.cards.is_empty());
            let panel = RectF {
                left: 0.0,
                top: 0.0,
                right: layout.size.0,
                bottom: layout.size.1,
            };
            for (index, card) in layout.cards.iter().enumerate() {
                assert!(inside(&card.rect, &panel));
                assert!(inside(&card.picture, &card.rect));
                let middle = (
                    (card.rect.left + card.rect.right) / 2.0,
                    (card.rect.top + card.rect.bottom) / 2.0,
                );
                assert_eq!(layout.card_at(middle.0, middle.1), Some(index));
            }
        }
    }

    #[test]
    fn pictures_keep_the_proportions_of_their_windows() {
        let layout = arrange(&[(1600.0, 900.0)], ROOM);
        let picture = layout.cards[0].picture;
        let ratio = (picture.right - picture.left) / (picture.bottom - picture.top);
        assert!((ratio - 16.0 / 9.0).abs() < 0.01);
    }

    #[test]
    fn few_windows_have_the_largest_pictures() {
        let few = arrange(&[(1600.0, 900.0); 2], ROOM);
        let many = arrange(&[(1600.0, 900.0); 24], ROOM);
        let tall = |layout: &Layout| layout.cards[0].rect.bottom - layout.cards[0].rect.top;
        assert!(tall(&few) > tall(&many));
    }

    #[test]
    fn up_and_down_go_between_rows() {
        let layout = arrange(&[(1600.0, 900.0); 12], ROOM);
        let second = layout.vertical(0, true);
        assert!(layout.cards[second].rect.top > layout.cards[0].rect.top);
        assert_eq!(layout.vertical(0, false), 0);
        assert!(layout.vertical(second, false) < second);
        assert_eq!(layout.vertical(99, true), 99);
    }
}
