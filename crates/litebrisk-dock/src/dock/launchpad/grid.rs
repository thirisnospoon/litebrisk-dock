//! Where the cells of a paged grid are, in pixels. Pages follow each other to the right on one
//! long strip; a cell's place on the strip follows from its index alone.

use platform::compose::RectF;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Grid {
    pub(super) columns: usize,
    pub(super) rows: usize,
    pub(super) cell: (f32, f32),
    /// The part of a page that holds cells.
    pub(super) area: RectF,
    /// From one page to the next.
    pub(super) page: f32,
}

/// Where in a cell a point is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    /// On the icon's side: an icon dropped here goes before the cell.
    Before,
    Middle,
    After,
}

/// The share of a cell's width on each side that counts as beside its icon.
const SIDE: f32 = 0.27;

impl Grid {
    /// As many cells of about `nominal` pixels as fit in `area`, at most `most` columns and
    /// rows, stretched to fill it.
    pub(super) fn fitted(
        area: RectF,
        nominal: (f32, f32),
        most: (usize, usize),
        page: f32,
    ) -> Self {
        let fit = |length: f32, cell: f32, most: usize| {
            ((length / cell).floor().max(1.0) as usize).min(most.max(1))
        };
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let columns = fit(width, nominal.0, most.0);
        let rows = fit(height, nominal.1, most.1);
        Self {
            columns,
            rows,
            cell: (width / columns as f32, height / rows as f32),
            area,
            page,
        }
    }

    pub(super) fn per_page(&self) -> usize {
        self.columns * self.rows
    }

    /// How many pages `count` cells take; an empty grid still has one.
    pub(super) fn pages(&self, count: usize) -> usize {
        count.div_ceil(self.per_page()).max(1)
    }

    pub(super) fn page_of(&self, index: usize) -> usize {
        index / self.per_page()
    }

    /// The middle of a cell on the strip.
    pub(super) fn center(&self, index: usize) -> (f32, f32) {
        let place = index % self.per_page();
        let (column, row) = (place % self.columns, place / self.columns);
        (
            self.page_of(index) as f32 * self.page
                + self.area.left
                + (column as f32 + 0.5) * self.cell.0,
            self.area.top + (row as f32 + 0.5) * self.cell.1,
        )
    }

    /// The cell under a point of the window while `page` shows, whether or not it is taken.
    pub(super) fn index_at(&self, x: f32, y: f32, page: usize) -> Option<(usize, Part)> {
        let (across, down) = (
            (x - self.area.left) / self.cell.0,
            (y - self.area.top) / self.cell.1,
        );
        if across < 0.0 || down < 0.0 || across >= self.columns as f32 || down >= self.rows as f32 {
            return None;
        }
        let part = match across.fract() {
            f if f < SIDE => Part::Before,
            f if f > 1.0 - SIDE => Part::After,
            _ => Part::Middle,
        };
        let place = down as usize * self.columns + across as usize;
        Some((page * self.per_page() + place, part))
    }

    /// The cell an arrow key leads to from `from`, by columns and rows; it stays inside
    /// `count` cells, and goes on to the next page at a side.
    pub(super) fn step(&self, from: usize, across: i32, down: i32, count: usize) -> usize {
        let last = count.saturating_sub(1);
        let page = self.page_of(from);
        let place = from % self.per_page();
        let column = (place % self.columns) as i32 + across;
        let row = place / self.columns;
        if column < 0 || column >= self.columns as i32 {
            // Into the same row of the page beside, at its near edge.
            let Some(beside) = page.checked_add_signed(across.signum() as isize) else {
                return from;
            };
            let edge = if across > 0 { 0 } else { self.columns - 1 };
            let target = beside * self.per_page() + row * self.columns + edge;
            return if beside < self.pages(count) {
                target.min(last)
            } else {
                from
            };
        }
        let row = row as i32 + down;
        if row < 0 || row >= self.rows as i32 {
            return from;
        }
        let target = page * self.per_page() + row as usize * self.columns + column as usize;
        if target > last && down > 0 && self.page_of(last) == page {
            // A short last row: its last cell, when that is lower than here.
            return if last / self.columns > from / self.columns {
                last
            } else {
                from
            };
        }
        target.min(last)
    }
}

/// Where the item at `from` stands in the list after it is dropped on `part` of the cell at
/// `at`, when that is another place.
pub(super) fn moved(from: usize, at: usize, part: Part, count: usize) -> Option<usize> {
    let at = at.min(count.saturating_sub(1));
    let to = match part {
        Part::Before if at > from => at - 1,
        Part::After if at < from => at + 1,
        Part::Before | Part::After => at,
        Part::Middle => return None,
    };
    (to != from).then_some(to)
}

/// The page a drag of the strip ends on: the next one after a quarter of the width.
pub(super) fn page_after_drag(page: usize, pages: usize, dragged: f32, width: f32) -> usize {
    let quarter = width / 4.0;
    if dragged < -quarter {
        (page + 1).min(pages.saturating_sub(1))
    } else if dragged > quarter {
        page.saturating_sub(1)
    } else {
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Grid {
        let area = RectF {
            left: 100.0,
            top: 50.0,
            right: 700.0,
            bottom: 350.0,
        };
        Grid::fitted(area, (150.0, 100.0), (8, 6), 800.0)
    }

    #[test]
    fn cells_fill_the_area() {
        let grid = grid();
        assert_eq!((grid.columns, grid.rows), (4, 3));
        assert_eq!(grid.cell, (150.0, 100.0));
        assert_eq!(grid.pages(0), 1);
        assert_eq!(grid.pages(12), 1);
        assert_eq!(grid.pages(13), 2);
    }

    #[test]
    fn an_area_smaller_than_a_cell_still_holds_one() {
        let area = RectF {
            left: 0.0,
            top: 0.0,
            right: 50.0,
            bottom: 50.0,
        };
        assert_eq!(
            Grid::fitted(area, (150.0, 100.0), (8, 6), 50.0).per_page(),
            1
        );
    }

    #[test]
    fn a_cell_is_found_under_its_middle_on_every_page() {
        let grid = grid();
        for index in 0..30 {
            let page = grid.page_of(index);
            let (x, y) = grid.center(index);
            let on_screen = x - page as f32 * grid.page;
            assert_eq!(
                grid.index_at(on_screen, y, page),
                Some((index, Part::Middle))
            );
        }
        assert_eq!(grid.index_at(99.0, 60.0, 0), None);
        assert_eq!(grid.index_at(710.0, 60.0, 0), None);
        assert_eq!(grid.index_at(105.0, 60.0, 0), Some((0, Part::Before)));
        assert_eq!(grid.index_at(245.0, 60.0, 0), Some((0, Part::After)));
    }

    #[test]
    fn arrows_stay_inside_and_cross_pages() {
        let grid = grid();
        assert_eq!(grid.step(0, 1, 0, 30), 1);
        assert_eq!(grid.step(0, -1, 0, 30), 0);
        assert_eq!(grid.step(0, 0, -1, 30), 0);
        assert_eq!(grid.step(3, 1, 0, 30), 12);
        assert_eq!(grid.step(12, -1, 0, 30), 3);
        assert_eq!(grid.step(27, 1, 0, 30), 27);
        // The last page holds 24..30: a row of four and one of two.
        assert_eq!(grid.step(27, 0, 1, 30), 29);
        assert_eq!(grid.step(29, 0, 1, 30), 29);
        assert_eq!(grid.step(0, 1, 0, 0), 0);
    }

    #[test]
    fn a_dropped_item_goes_beside_the_cell() {
        assert_eq!(moved(0, 2, Part::Before, 5), Some(1));
        assert_eq!(moved(0, 2, Part::After, 5), Some(2));
        assert_eq!(moved(4, 2, Part::Before, 5), Some(2));
        assert_eq!(moved(4, 2, Part::After, 5), Some(3));
        assert_eq!(moved(2, 2, Part::After, 5), None);
        assert_eq!(moved(1, 2, Part::Before, 5), None);
        assert_eq!(moved(0, 40, Part::After, 5), Some(4));
        assert_eq!(moved(0, 2, Part::Middle, 5), None);
    }

    #[test]
    fn a_long_drag_turns_the_page_and_a_short_one_does_not() {
        assert_eq!(page_after_drag(1, 3, -300.0, 800.0), 2);
        assert_eq!(page_after_drag(2, 3, -300.0, 800.0), 2);
        assert_eq!(page_after_drag(1, 3, 300.0, 800.0), 0);
        assert_eq!(page_after_drag(1, 3, 100.0, 800.0), 1);
    }
}
