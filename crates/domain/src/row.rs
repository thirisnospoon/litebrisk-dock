//! The row of icons while one of them is carried to another place.
//!
//! Every icon takes up some room, one slot at rest, and there may be empty room before, between
//! and after them. Lifting an icon turns its room into empty room of the same size, aiming at
//! another place closes the one and opens the other, and putting the icon down gives it the
//! room open there. The motions mirror each other, so the row keeps its width while a place is
//! open and nothing jumps at any step.

use std::time::Duration;

use crate::magnify::{self, Cell, Hover, Layout, Metrics};
use crate::spring::Spring;

#[derive(Debug, Clone)]
pub struct Row {
    settle: Duration,
    /// The room each icon takes, in slots.
    icons: Vec<Spring>,
    /// The empty room before each icon, and after the last.
    gaps: Vec<Spring>,
}

impl Row {
    /// `count` icons at rest, whose places open and close in `settle`.
    #[must_use]
    pub fn new(count: usize, settle: Duration) -> Self {
        Self {
            settle,
            icons: vec![Spring::new(1.0, settle); count],
            gaps: vec![Spring::new(0.0, settle); count + 1],
        }
    }

    /// How many icons are in the row, without a lifted one.
    #[must_use]
    pub fn len(&self) -> usize {
        self.icons.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.icons.is_empty()
    }

    /// Takes the icon at `index` out and leaves its place open.
    pub fn lift(&mut self, index: usize) {
        if index >= self.icons.len() {
            return;
        }
        let room = self.icons.remove(index);
        let after = self.gaps.remove(index + 1);
        self.gaps[index].join(&room);
        self.gaps[index].join(&after);
        self.aim(Some(index));
    }

    /// Opens the place before the icon now at `at`, or after the last, and closes the others.
    /// `None` closes them all.
    pub fn aim(&mut self, at: Option<usize>) {
        for (index, gap) in self.gaps.iter_mut().enumerate() {
            gap.set_target(if at == Some(index) { 1.0 } else { 0.0 });
        }
    }

    /// Puts an icon into the place at `at`, in the room open there.
    pub fn land(&mut self, at: usize) {
        let at = at.min(self.icons.len());
        self.aim(Some(at));
        let closed = Spring::new(0.0, self.settle);
        let room = std::mem::replace(&mut self.gaps[at], closed);
        self.gaps.insert(at, closed);
        self.icons.insert(at, room);
    }

    pub fn step(&mut self, dt: Duration) {
        for spring in self.icons.iter_mut().chain(&mut self.gaps) {
            spring.step(dt);
        }
    }

    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.icons.iter().chain(&self.gaps).all(Spring::is_settled)
    }

    /// Lays the icons out as they are now.
    pub fn layout(&self, metrics: &Metrics, hover: Option<Hover>, out: &mut Layout) {
        let last = self.gaps.last().map(|gap| Cell::Gap(gap.value()));
        let final_icon = self.icons.len().saturating_sub(1);
        let cells = self
            .gaps
            .iter()
            .zip(&self.icons)
            .enumerate()
            .flat_map(move |(index, (gap, icon))| {
                let apart = if index == final_icon {
                    metrics.apart
                } else {
                    0.0
                };
                [Cell::Gap(gap.value() + apart), Cell::Icon(icon.value())]
            })
            .chain(last);
        magnify::layout(metrics, cells, hover, out);
    }
}

/// The place in a resting row of `count` icons at `x` along the dock, the nearest end's when
/// `x` is outside. The place of an icon set apart is not given to others.
#[must_use]
pub fn place_at(metrics: &Metrics, count: usize, x: f32) -> usize {
    let pitch = metrics.pitch();
    let offset = x + (count as f32 + metrics.apart) * pitch / 2.0;
    let taken = if metrics.apart > 0.0 { 2 } else { 1 };
    ((offset / pitch).floor().max(0.0) as usize).min(count.saturating_sub(taken))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTLE: Duration = Duration::from_millis(200);
    const FRAME: Duration = Duration::from_millis(8);
    const METRICS: Metrics = Metrics {
        icon: 48.0,
        gap: 6.0,
        padding: 8.0,
        max_scale: 1.75,
        reach: 2.5,
        apart: 0.0,
    };

    fn laid_out(row: &Row) -> Layout {
        let mut out = Layout::default();
        row.layout(&METRICS, None, &mut out);
        out
    }

    fn centers(row: &Row) -> Vec<f32> {
        laid_out(row).slots.iter().map(|slot| slot.center).collect()
    }

    fn settle(row: &mut Row) {
        for _ in 0..100 {
            row.step(FRAME);
        }
        assert!(row.is_settled());
    }

    fn close(a: &[f32], b: &[f32]) {
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(b) {
            assert!((a - b).abs() < 0.1, "{a} and {b}");
        }
    }

    #[test]
    fn lifting_an_icon_moves_no_other() {
        let mut row = Row::new(5, SETTLE);
        let mut rest = centers(&row);
        row.lift(2);
        rest.remove(2);
        close(&centers(&row), &rest);
        assert!(row.is_settled());
    }

    #[test]
    fn the_row_keeps_its_width_while_the_place_moves() {
        let mut row = Row::new(5, SETTLE);
        let width = |row: &Row| {
            let out = laid_out(row);
            out.right - out.left
        };
        let rest = width(&row);
        row.lift(1);
        for at in [2, 4, 0, 3] {
            row.aim(Some(at));
            for _ in 0..5 {
                row.step(FRAME);
                assert!((width(&row) - rest).abs() < 0.2, "{} {rest}", width(&row));
            }
        }
    }

    #[test]
    fn an_icon_put_down_half_way_makes_nothing_jump() {
        let mut row = Row::new(4, SETTLE);
        row.lift(0);
        row.aim(Some(2));
        for _ in 0..4 {
            row.step(FRAME);
        }
        let before = centers(&row);
        row.land(2);
        let mut after = centers(&row);
        after.remove(2);
        close(&after, &before);
        settle(&mut row);
        close(&centers(&row), &centers(&Row::new(4, SETTLE)));
    }

    #[test]
    fn the_row_closes_up_when_the_icon_is_taken_away() {
        let mut row = Row::new(4, SETTLE);
        row.lift(3);
        row.aim(None);
        settle(&mut row);
        close(&centers(&row), &centers(&Row::new(3, SETTLE)));
    }

    #[test]
    fn an_icon_can_be_lifted_while_its_place_still_opens() {
        let mut row = Row::new(3, SETTLE);
        row.lift(0);
        row.aim(Some(2));
        row.step(FRAME);
        row.land(2);
        let mut before = centers(&row);
        row.lift(2);
        before.remove(2);
        close(&centers(&row), &before);
    }

    #[test]
    fn places_are_found_by_the_resting_slots() {
        let row = Row::new(4, SETTLE);
        for (index, center) in centers(&row).into_iter().enumerate() {
            assert_eq!(place_at(&METRICS, 4, center), index);
            assert_eq!(place_at(&METRICS, 4, center + 20.0), index);
        }
        assert_eq!(place_at(&METRICS, 4, -1e4), 0);
        assert_eq!(place_at(&METRICS, 4, 1e4), 3);
        assert_eq!(place_at(&METRICS, 0, 0.0), 0);
    }

    #[test]
    fn an_icon_set_apart_stays_last_behind_its_room() {
        let metrics = Metrics {
            apart: 0.5,
            ..METRICS
        };
        let row = Row::new(3, SETTLE);
        let mut out = Layout::default();
        row.layout(&metrics, None, &mut out);
        let pitch = metrics.pitch();
        let steps = |i: usize| out.slots[i + 1].center - out.slots[i].center;
        assert!((steps(0) - pitch).abs() < 0.01);
        assert!((steps(1) - 1.5 * pitch).abs() < 0.01);
        assert!((out.right - out.left - metrics.rest_width(3)).abs() < 0.01);
        for (index, slot) in out.slots.iter().take(2).enumerate() {
            assert_eq!(place_at(&metrics, 3, slot.center), index);
        }
        assert_eq!(place_at(&metrics, 3, 1e4), 1);
    }
}
