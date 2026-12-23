//! Dragging a tile: beside another it makes room, on another it makes a folder or goes into
//! one, out of an open folder it goes back to the grid, at the side it turns the page.

use domain::launchpad::{Entry, Order, Spot};
use platform::PointPx;
use platform::compose::Transform;
use platform::window::WindowRef;

use super::board::{Cell, CellId, Kit, Visual};
use super::grid::{Part, moved};
use super::look;
use super::view::{REST_TIMER, TURN_TIMER, View};

pub(super) struct Drag {
    cell: Cell,
    pub(super) visual: Visual,
    /// Its tile on the board it is over.
    index: usize,
    /// The order when the drag began, for Esc.
    before: Order,
    /// The order without the drag's moves, each page as it was: every move starts from it, so
    /// what made room for the tile on its way goes back. `None` inside a folder.
    base: Option<Order>,
    at: PointPx,
    /// From the pointer to the tile's middle.
    grab: (f32, f32),
    /// Where it moves to once it has rested there.
    rests: Option<Rest>,
    /// The tile it would go into.
    onto: Option<usize>,
    /// The way the page is about to turn.
    turning: i32,
}

/// A place the dragged tile rests over.
#[derive(Debug, PartialEq, Eq)]
enum Rest {
    /// The tile of the open folder whose place it takes.
    InFolder(usize),
    OnGrid(Spot),
}

impl Drag {
    fn middle(&self) -> (f32, f32) {
        (
            self.at.x as f32 + self.grab.0,
            self.at.y as f32 + self.grab.1,
        )
    }

    pub(super) fn place(&self, kit: &Kit) -> platform::Result<()> {
        let (x, y) = self.middle();
        // Smaller over the tile that takes it, so that one shows.
        let scale = if self.onto.is_some() {
            0.7
        } else {
            look::LIFTED_SCALE
        };
        let rise = kit.px(look::ICON_RISE);
        self.visual.layer.set_transform(Transform {
            scale_x: scale,
            scale_y: scale,
            x,
            // Around the icon rather than the middle of the tile.
            y: y - rise + rise * scale,
        })
    }
}

impl View {
    /// Lifts the tile at `index` of the board in use, held at `at`.
    pub(super) fn start_drag(&mut self, index: usize, at: PointPx) {
        let Some(before) = self.library.order.clone() else {
            return;
        };
        let (board, corner) = self.board();
        let Some(cell) = board.cell(index).cloned() else {
            return;
        };
        let middle = board.middle(index);
        let width = board.grid.cell.0;
        board.press(None);
        board.select(None);
        board.hide(index);
        let visual = match self.kit.draw(&cell, width) {
            Ok(visual) => visual,
            Err(error) => {
                self.board().0.release(middle);
                self.check(Err(error));
                return;
            }
        };
        let added = self.lifted.add(&visual.layer);
        self.check(added);
        self.drag = Some(Drag {
            cell,
            visual,
            index,
            before,
            base: None,
            at,
            grab: (
                corner.0 + middle.0 - at.x as f32,
                corner.1 + middle.1 - at.y as f32,
            ),
            rests: None,
            onto: None,
            turning: 0,
        });
        if self.open_folder().is_none()
            && let Some(&Some(place)) = self.places.get(index)
        {
            self.free_pages(place);
        }
        self.dirty = true;
    }

    /// Prepares the grid for the entry at `place` to be dragged over it: the pages stay as
    /// they are, and there is an empty one at the end.
    fn free_pages(&mut self, place: usize) {
        let entry = |order: &Order| order.entries().get(place).cloned();
        let Some(entry) = self.library.order.as_ref().and_then(entry) else {
            return;
        };
        let per_page = self.main.grid.per_page();
        self.library.keep_pages(self.sizes(), per_page);
        let Some(order) = &mut self.library.order else {
            return;
        };
        order.add_page();
        let (base, place) = (order.clone(), order.position(&entry));
        self.refresh(place);
        let index = place.and_then(|place| self.tile_of(place));
        if let Some(drag) = &mut self.drag {
            drag.base = Some(base);
            drag.rests = None;
            drag.index = index.unwrap_or(drag.index);
        }
    }

    /// Where a tile dropped on `part` of the grid's tile at `cell` goes.
    fn spot(&self, cell: usize, part: Part) -> Option<Spot> {
        let per_page = self.main.grid.per_page();
        let (page, first) = (cell / per_page, cell.is_multiple_of(per_page));
        let Some(place) = *self.places.get(cell)? else {
            return Some(Spot::PageEnd(page));
        };
        let entry = self.library.order.as_ref()?.entries().get(place)?.clone();
        Some(match part {
            Part::After => Spot::After(entry),
            _ if first => Spot::PageStart(page),
            _ => Spot::Before(entry),
        })
    }

    pub(super) fn move_drag(&mut self, window: WindowRef, at: PointPx) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.at = at;
        let index = drag.index;
        let is_app = matches!(drag.cell.id, CellId::App(_));
        self.dirty = true;
        let (x, y) = (at.x as f32, at.y as f32);
        if let Some(rect) = self.open_folder().map(|open| open.rect)
            && (x < rect.left || x >= rect.right || y < rect.top || y >= rect.bottom)
        {
            self.take_out(window);
            return;
        }
        let inside = self.open_folder().is_some();
        let edge = look::TURN_EDGE * self.kit.scale;
        let (board, corner) = self.board();
        let count = board.len();
        let x = x - corner.0;
        let hit = board.grid.index_at(x, y - corner.1, board.page());
        let mut onto = None;
        let mut rests = None;
        let mut beside = None;
        if let Some((cell, part)) = hit
            && cell != index
        {
            if part == Part::Middle && board.is_taken(cell) && is_app && !inside {
                onto = Some(cell);
            } else {
                // Where nothing can be dropped into, the middle counts as the far side.
                let part = match part {
                    Part::Middle if cell > index => Part::After,
                    Part::Middle => Part::Before,
                    side => side,
                };
                rests = if inside {
                    moved(index, cell, part, count).map(Rest::InFolder)
                } else {
                    beside = Some((cell, part));
                    None
                };
            }
        }
        let turning = if x < edge && board.page() > 0 {
            -1
        } else if x > board.grid.page - edge && board.page() + 1 < board.pages() {
            1
        } else {
            0
        };
        board.select(onto);
        if let Some((cell, part)) = beside {
            rests = self.spot(cell, part).map(Rest::OnGrid);
        }
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.onto = onto;
        if drag.rests != rests {
            drag.rests = rests;
            window.kill_timer(REST_TIMER);
            if drag.rests.is_some() {
                window.set_timer(REST_TIMER, look::REST);
            }
        }
        if drag.turning != turning {
            drag.turning = turning;
            window.kill_timer(TURN_TIMER);
            if turning != 0 {
                window.set_timer(TURN_TIMER, look::TURN);
            }
        }
    }

    /// The tile has rested beside another: the others move over.
    pub(super) fn make_room(&mut self, window: WindowRef) {
        window.kill_timer(REST_TIMER);
        let Some(drag) = &mut self.drag else {
            return;
        };
        let from = drag.index;
        match drag.rests.take() {
            Some(Rest::InFolder(to)) => self.move_in_folder(from, to),
            Some(Rest::OnGrid(spot)) => self.move_on_grid(from, &spot),
            None => {}
        }
    }

    fn move_in_folder(&mut self, from: usize, to: usize) {
        let Some(folder) = self.open_folder().map(|open| open.index) else {
            return;
        };
        let sizes = self.sizes();
        let places = self.library.folder_cells(folder, sizes).1;
        let (Some(&at), Some(&target), Some(order)) =
            (places.get(from), places.get(to), &mut self.library.order)
        else {
            return;
        };
        let before = if to > from { target + 1 } else { target };
        order.move_in_folder(folder, at, before);
        if let Some(drag) = &mut self.drag {
            drag.index = to;
        }
        let cells = self.library.folder_cells(folder, sizes).0;
        let shown = self.board().0.set(cells, Some(to));
        self.check(shown);
        // Its tile shows the first programs.
        self.refresh(None);
    }

    fn move_on_grid(&mut self, from: usize, spot: &Spot) {
        let Some(entry) = self.dragged_entry(from) else {
            return;
        };
        let base = self.drag.as_ref().and_then(|drag| drag.base.as_ref());
        let Some(order) = base.and_then(|base| base.moved(&entry, spot)) else {
            return;
        };
        let place = order.position(&entry);
        self.library.rearrange(order);
        self.refresh(place);
        let index = place.and_then(|place| self.tile_of(place));
        if let (Some(drag), Some(index)) = (&mut self.drag, index) {
            drag.index = index;
        }
    }

    fn dragged_entry(&self, index: usize) -> Option<Entry> {
        let place = (*self.places.get(index)?)?;
        self.library.order.as_ref()?.entries().get(place).cloned()
    }

    /// Turns the page the tile rests at the side of, and goes on while it stays there.
    pub(super) fn turn_for_drag(&mut self, window: WindowRef) {
        window.kill_timer(TURN_TIMER);
        let Some(drag) = &mut self.drag else {
            return;
        };
        let (by, at) = (std::mem::take(&mut drag.turning), drag.at);
        if by != 0 {
            self.turn(by);
            self.move_drag(window, at);
        }
    }

    /// The tile has left the open folder: it closes, and the drag goes on over the grid.
    fn take_out(&mut self, window: WindowRef) {
        let Some(folder) = self.open_folder().map(|open| open.index) else {
            return;
        };
        let places = self.library.folder_cells(folder, self.sizes()).1;
        let taken = self
            .drag
            .as_ref()
            .and_then(|drag| places.get(drag.index).copied())
            .zip(self.library.order.as_mut())
            .and_then(|(app, order)| order.take_out(folder, app));
        let Some(taken) = taken else {
            self.cancel_drag(window);
            return;
        };
        self.close_folder();
        self.free_pages(taken);
        window.kill_timer(REST_TIMER);
    }

    pub(super) fn drop_drag(&mut self, window: WindowRef) {
        // Let go before the others had moved over.
        self.make_room(window);
        let Some(drag) = self.end_drag(window) else {
            return;
        };
        if drag.base.is_none() {
            let (x, y) = drag.middle();
            let (board, corner) = self.board();
            board.release((x - corner.0, y - corner.1));
            board.select(None);
            self.save_if_changed(&drag.before);
            return;
        }
        let entry = self.dragged_entry(drag.index);
        let place = |tile: usize| self.places.get(tile).copied().flatten();
        if let Some((from, onto)) = place(drag.index).zip(drag.onto.and_then(place))
            && let Some(order) = &mut self.library.order
        {
            order.join(from, onto);
        }
        let page = self.main.page();
        let (sizes, per_page) = (self.sizes(), self.main.grid.per_page());
        self.library.keep_pages(sizes, per_page);
        // Gone when it went into a folder.
        let order = self.library.order.as_ref();
        let place = order.and_then(|order| order.position(entry.as_ref()?));
        self.refresh(place);
        // Pages left empty are gone, and the others may have another number.
        if let Some(tile) = place.and_then(|place| self.tile_of(place))
            && self.main.grid.page_of(tile) != page
        {
            self.main.jump_to(self.main.grid.page_of(tile));
            self.show_dots();
        }
        self.main.release(drag.middle());
        self.save_if_changed(&drag.before);
    }

    /// Ends a drag as if it had not begun.
    pub(super) fn cancel_drag(&mut self, window: WindowRef) {
        let Some(drag) = self.end_drag(window) else {
            return;
        };
        self.library.order = Some(drag.before);
        if self.open_folder().is_some() {
            self.close_folder();
        }
        self.refresh(None);
    }

    fn end_drag(&mut self, window: WindowRef) -> Option<Drag> {
        window.kill_timer(REST_TIMER);
        window.kill_timer(TURN_TIMER);
        let drag = self.drag.take()?;
        let cleared = self.lifted.clear();
        self.check(cleared);
        self.dirty = true;
        Some(drag)
    }
}
