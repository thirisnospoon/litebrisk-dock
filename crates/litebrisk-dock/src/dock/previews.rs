//! The pictures of an app's windows above its icon, as pure layout: a row of cards, each with
//! the window's picture, a button that closes it in the picture's corner, and under it the app's
//! icon and the window's title. Lengths are in DIPs from the
//! top-left corner.

use platform::compose::RectF;

use super::style::OVERFLOW_PADDING;

/// The most a picture takes, and the least width of a card's content, so a title fits.
const PICTURE: (f32, f32) = (232.0, 140.0);
const MIN_CONTENT: f32 = 132.0;
const INSET: f32 = 8.0;
/// The least room for a picture, which is also enough for the icon in place of a missing one.
const MIN_PICTURE_HEIGHT: f32 = 64.0;
/// The line with the title, under the picture.
const TITLE: f32 = 32.0;
pub(crate) const ICON: f32 = 16.0;
const ICON_SPACE: f32 = 7.0;
pub(crate) const CLOSE: f32 = 22.0;
/// Between the button and the edges of the picture.
const CLOSE_INSET: f32 = 6.0;
pub(crate) const PICTURE_RADIUS: f32 = 8.0;
/// How far the pictures shrink when the cards do not fit, before some are left out.
const SHRINK: [f32; 4] = [1.0, 0.85, 0.7, 0.55];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Card {
    /// What lights up and takes the click.
    pub(crate) rect: RectF,
    pub(crate) picture: RectF,
    pub(crate) close: RectF,
}

impl Card {
    /// The most width the title takes.
    pub(crate) fn title_width(&self) -> f32 {
        self.rect.right - INSET - self.title_left()
    }

    pub(crate) fn icon_left(&self) -> f32 {
        self.rect.left + INSET
    }

    pub(crate) fn title_left(&self) -> f32 {
        self.icon_left() + ICON + ICON_SPACE
    }

    pub(crate) fn title_middle(&self) -> f32 {
        self.rect.bottom - TITLE / 2.0
    }
}

/// What of the cards is under a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hit {
    Card(usize),
    Close(usize),
}

/// Lays out a card for each window, given the size of its picture, in at most `room`. Windows
/// that do not fit are left out from the end. Returns the cards and the size of it all.
pub(crate) fn arrange(sizes: &[(f32, f32)], room: f32) -> (Vec<Card>, (f32, f32)) {
    let fits = |shrink: f32| {
        let (cards, size) = lay_out(sizes, shrink);
        (size.0 <= room).then_some((cards, size))
    };
    if let Some(all) = SHRINK.into_iter().find_map(fits) {
        return all;
    }
    let smallest = SHRINK[SHRINK.len() - 1];
    let mut count = sizes.len();
    loop {
        count = count.saturating_sub(1);
        let (cards, size) = lay_out(&sizes[..count], smallest);
        if count <= 1 || size.0 <= room {
            return (cards, size);
        }
    }
}

fn lay_out(sizes: &[(f32, f32)], shrink: f32) -> (Vec<Card>, (f32, f32)) {
    let most = (PICTURE.0 * shrink, PICTURE.1 * shrink);
    let top = OVERFLOW_PADDING;
    let pictures: Vec<(f32, f32)> = sizes
        .iter()
        .map(|&(width, height)| {
            // Never larger than the window itself.
            let scale = (most.0 / width.max(1.0))
                .min(most.1 / height.max(1.0))
                .min(1.0);
            (width * scale, height * scale)
        })
        .collect();
    let tallest = pictures
        .iter()
        .fold(MIN_PICTURE_HEIGHT, |most, picture| most.max(picture.1));
    let bottom = top + INSET + tallest + TITLE;
    let mut left = OVERFLOW_PADDING;
    let cards = pictures
        .into_iter()
        .map(|(width, height)| {
            let content = width.max(MIN_CONTENT);
            let right = left + content + 2.0 * INSET;
            let picture_left = left + INSET + (content - width) / 2.0;
            let picture_top = top + INSET + (tallest - height) / 2.0;
            // A small picture leaves the button in the corner of the card.
            let small = width < 2.0 * CLOSE || height < 2.0 * CLOSE;
            let (close_right, close_top) = if small {
                (right - CLOSE_INSET, top + CLOSE_INSET)
            } else {
                (
                    picture_left + width - CLOSE_INSET,
                    picture_top + CLOSE_INSET,
                )
            };
            let card = Card {
                rect: RectF {
                    left,
                    top,
                    right,
                    bottom,
                },
                picture: RectF {
                    left: picture_left,
                    top: picture_top,
                    right: picture_left + width,
                    bottom: picture_top + height,
                },
                close: RectF {
                    left: close_right - CLOSE,
                    top: close_top,
                    right: close_right,
                    bottom: close_top + CLOSE,
                },
            };
            left = right;
            card
        })
        .collect();
    (cards, (left + OVERFLOW_PADDING, bottom + OVERFLOW_PADDING))
}

pub(crate) fn hit(cards: &[Card], x: f32, y: f32) -> Option<Hit> {
    let index = cards.iter().position(|card| contains(&card.rect, x, y))?;
    Some(if contains(&cards[index].close, x, y) {
        Hit::Close(index)
    } else {
        Hit::Card(index)
    })
}

fn contains(rect: &RectF, x: f32, y: f32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: (f32, f32) = (1920.0, 1080.0);

    #[test]
    fn a_picture_keeps_its_shape_inside_its_card() {
        for size in [WIDE, (400.0, 1600.0), (90.0, 40.0)] {
            let (cards, _) = arrange(&[size], 1000.0);
            let Card { rect, picture, .. } = cards[0];
            let (width, height) = (picture.right - picture.left, picture.bottom - picture.top);
            assert!((width / height - size.0 / size.1).abs() < 0.01, "{size:?}");
            assert!(width <= size.0 && width <= PICTURE.0 + 0.01);
            assert!(picture.left >= rect.left && picture.right <= rect.right);
            assert!(picture.top >= rect.top && picture.bottom <= rect.bottom - TITLE);
        }
    }

    #[test]
    fn cards_shrink_before_any_is_left_out() {
        let (four, large) = arrange(&[WIDE; 4], 1200.0);
        let (also_four, small) = arrange(&[WIDE; 4], 800.0);
        assert_eq!((four.len(), also_four.len()), (4, 4));
        assert!(small.0 <= 800.0 && small.0 < large.0);
        let (fewer, size) = arrange(&[WIDE; 12], 800.0);
        assert!((2..12).contains(&fewer.len()) && size.0 <= 800.0);
        assert_eq!(arrange(&[WIDE; 3], 10.0).0.len(), 1);
    }

    #[test]
    fn the_close_button_is_apart_from_the_rest_of_its_card() {
        let (cards, size) = arrange(&[WIDE; 2], 1000.0);
        let close = cards[1].close;
        assert_eq!(
            hit(&cards, close.left + 1.0, close.top + 1.0),
            Some(Hit::Close(1))
        );
        let picture = cards[1].picture;
        assert_eq!(
            hit(&cards, picture.left + 1.0, picture.top + 1.0),
            Some(Hit::Card(1))
        );
        assert_eq!(hit(&cards, size.0 - 1.0, size.1 - 1.0), None);
        assert!(cards[0].title_width() > 80.0);
        let (tiny, _) = arrange(&[(0.0, 0.0)], 1000.0);
        assert!(tiny[0].close.right <= tiny[0].rect.right);
    }
}
