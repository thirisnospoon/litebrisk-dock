//! A folder open over the grid: its name and its own small grid. It grows out of its tile.

use domain::spring::Spring;
use platform::compose::{Layer, RectF, Transform};

use super::board::{Board, Cell, Kit};
use super::grid::Grid;
use super::look;
use super::parts::{Dots, Field, FieldLook, Line};
use crate::dock::draw::draw_background;
use crate::dock::style;

pub(super) struct Open {
    /// Its place in the order.
    pub(super) index: usize,
    pub(super) board: Board,
    /// On the screen, in pixels.
    pub(super) rect: RectF,
    pub(super) name: Line,
    pub(super) editing: bool,
    pub(super) opening: Spring,
    pub(super) layer: Layer,
    field: Field,
    dots: Dots,
    /// The middle of its tile, which it opens from.
    from: (f32, f32),
}

impl Open {
    pub(super) fn new(
        kit: &Kit,
        index: usize,
        name: &str,
        cells: Vec<Cell>,
        from: (f32, f32),
        screen: RectF,
    ) -> platform::Result<Self> {
        let (room, title) = (kit.px(look::FOLDER_ROOM), kit.px(look::FOLDER_TITLE));
        let cell = (kit.px(look::FOLDER_CELL.0), kit.px(look::FOLDER_CELL.1));
        let (columns, rows) = shape(cells.len(), look::FOLDER_MOST);
        let wide = screen.right - screen.left;
        let high = screen.bottom - screen.top;
        let width = (columns as f32 * cell.0 + 2.0 * room).min(wide);
        let height = (rows as f32 * cell.1 + title + kit.px(look::FOLDER_BOTTOM)).min(high);
        let left = (screen.left + (wide - width) / 2.0).round();
        let top = (screen.top + (high - height) / 2.0).round();
        let area = RectF {
            left: room,
            top: title,
            right: width - room,
            bottom: height - kit.px(look::FOLDER_BOTTOM),
        };
        let mut board = Board::new(kit, Grid::fitted(area, cell, look::FOLDER_MOST, width))?;
        board.set(cells, None)?;

        let layer = kit.compositor.create_layer()?;
        let plate = kit.compositor.create_layer()?;
        plate.set_image(Some(&draw_background(
            &kit.compositor,
            width,
            height,
            look::FOLDER_RADIUS * kit.scale,
            style::POPUP_FILL,
        )?))?;
        // Tiles of the pages beside slide under its edges.
        board.view.set_clip(Some(RectF {
            left: 1.0,
            top: 0.0,
            right: width - 1.0,
            bottom: height,
        }))?;
        let field = Field::new(
            kit,
            FieldLook {
                size: look::TITLE,
                font: (look::TITLE_SIZE, 600),
                search: false,
                hint: "Name this folder",
            },
        )?;
        let middle = (width / 2.0, height - kit.px(look::FOLDER_BOTTOM) / 2.0);
        let dots = Dots::new(kit, middle)?;
        for child in [&plate, &board.view, &field.layer, &dots.layer] {
            layer.add(child)?;
        }
        let mut opening = Spring::new(0.0, look::FOLDER_SETTLE);
        opening.set_target(1.0);
        let mut open = Self {
            index,
            board,
            rect: RectF {
                left,
                top,
                right: left + width,
                bottom: top + height,
            },
            name: Line::new(name),
            // A folder without a name asks for one.
            editing: name.is_empty(),
            opening,
            layer,
            field,
            dots,
            from,
        };
        let title = open.title_rect(kit);
        open.field.layer.set_transform(Transform::translate(
            title.left - open.rect.left,
            title.top - open.rect.top,
        ))?;
        open.draw_name(kit)?;
        open.show_page(kit)?;
        Ok(open)
    }

    /// The name's field on the screen.
    pub(super) fn title_rect(&self, kit: &Kit) -> RectF {
        let width = self.rect.right - self.rect.left;
        let left = self.rect.left + ((width - kit.px(look::TITLE.0)) / 2.0).round();
        let top = self.rect.top + kit.px(16.0);
        self.field.rect(kit, left, top)
    }

    pub(super) fn draw_name(&self, kit: &Kit) -> platform::Result<()> {
        self.field.draw(kit, &self.name, self.editing)
    }

    pub(super) fn show_page(&mut self, kit: &Kit) -> platform::Result<()> {
        self.dots.show(kit, self.board.page(), self.board.pages())
    }

    pub(super) fn dot_at(&self, kit: &Kit, x: f32, y: f32) -> Option<usize> {
        self.dots.at(kit, x - self.rect.left, y - self.rect.top)
    }

    pub(super) fn is_closing(&self) -> bool {
        self.opening.target() == 0.0
    }

    /// Places it between its tile and the middle of the screen.
    pub(super) fn place(&self) -> platform::Result<()> {
        let open = self.opening.value();
        let scale = 0.25 + 0.75 * open;
        let middle = (
            (self.rect.left + self.rect.right) / 2.0,
            (self.rect.top + self.rect.bottom) / 2.0,
        );
        let at = |from: f32, to: f32| from + (to - from) * open;
        self.layer.set_transform(Transform {
            scale_x: scale,
            scale_y: scale,
            x: at(self.from.0, middle.0) - (middle.0 - self.rect.left) * scale,
            y: at(self.from.1, middle.1) - (middle.1 - self.rect.top) * scale,
        })?;
        self.layer.set_opacity(open)
    }
}

/// Columns and rows for `count` programs: wide enough for a name, and no wider than needed.
fn shape(count: usize, most: (usize, usize)) -> (usize, usize) {
    let columns = count.clamp(3, most.0);
    (columns, count.div_ceil(columns).clamp(1, most.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_as_large_as_its_programs_need() {
        assert_eq!(shape(1, (5, 3)), (3, 1));
        assert_eq!(shape(4, (5, 3)), (4, 1));
        assert_eq!(shape(6, (5, 3)), (5, 2));
        assert_eq!(shape(50, (5, 3)), (5, 3));
    }
}
