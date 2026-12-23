//! A paged grid of tiles on the screen: programs and folders with their names. Tiles glide to
//! new places; only those on the page shown and beside it have anything drawn.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use domain::spring::Spring;
use platform::compose::{Compositor, Image, Layer, Transform};
use platform::text::{Font, Fonts};

use super::grid::Grid;
use super::icons::{Icons, Key};
use super::library::IconSizes;
use super::look;
use crate::dock::draw::rounded;
use crate::dock::style;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum CellId {
    App(String),
    /// By its first program: folders have no id, and may have the same name.
    Folder(String),
    /// By its path.
    File(String),
    /// A page of Windows' settings, by its address.
    Page(&'static str),
    /// The room left at the end of a page, by its place on the board.
    Blank(usize),
}

/// What a tile shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Cell {
    pub(super) id: CellId,
    pub(super) label: String,
    /// The program's icon, or the first few of a folder.
    pub(super) icons: Vec<Key>,
}

impl Cell {
    pub(super) fn blank(place: usize) -> Self {
        Self {
            id: CellId::Blank(place),
            label: String::new(),
            icons: Vec::new(),
        }
    }

    pub(super) fn is_blank(&self) -> bool {
        matches!(self.id, CellId::Blank(_))
    }
}

/// What tiles are drawn with.
pub(super) struct Kit {
    pub(super) compositor: Compositor,
    pub(super) fonts: Fonts,
    pub(super) icons: Icons,
    pub(super) scale: f32,
    plate: Image,
    placeholder: Image,
    highlight: Image,
}

impl Kit {
    pub(super) fn new(compositor: Compositor, scale: f32) -> platform::Result<Self> {
        let square = |edge: f32, radius: f32, color| {
            let edge = (edge * scale).round();
            rounded(&compositor, edge, edge, radius * scale, color)
        };
        let wide = look::ICON + 2.0 * look::HIGHLIGHT_ROOM;
        Ok(Self {
            plate: square(look::ICON, look::PLATE_RADIUS, look::PLATE)?,
            placeholder: square(look::ICON, look::PLATE_RADIUS, look::PLACEHOLDER)?,
            highlight: square(
                wide,
                look::PLATE_RADIUS + look::HIGHLIGHT_ROOM / 2.0,
                style::HOVER_FILL,
            )?,
            fonts: Fonts::new()?,
            icons: Icons::default(),
            compositor,
            scale,
        })
    }

    pub(super) fn px(&self, length: f32) -> f32 {
        (length * self.scale).round()
    }

    pub(super) fn font(&self, size: f32, weight: u16) -> Font {
        Font {
            family: style::TEXT_FONT,
            size: size * self.scale,
            weight,
        }
    }

    pub(super) fn icon_sizes(&self) -> IconSizes {
        IconSizes::at(self.scale)
    }

    /// A tile around its middle at the origin.
    pub(super) fn draw(&self, cell: &Cell, width: f32) -> platform::Result<Visual> {
        let layer = self.compositor.create_layer()?;
        let put = |x: f32, y: f32| -> platform::Result<Layer> {
            let child = self.compositor.create_layer()?;
            child.set_transform(Transform::translate(x, y))?;
            layer.add(&child)?;
            Ok(child)
        };
        let size = self.icon_sizes().full as f32;
        let (left, top) = (
            -(size / 2.0).round(),
            -(size / 2.0).round() - self.px(look::ICON_RISE),
        );
        let mut icons = Vec::with_capacity(cell.icons.len());
        match cell.id {
            CellId::Blank(_) => {}
            CellId::App(_) | CellId::File(_) | CellId::Page(_) => {
                for key in &cell.icons {
                    let child = put(left, top)?;
                    child.set_image(Some(self.icons.image(key).unwrap_or(&self.placeholder)))?;
                    icons.push((key.clone(), child));
                }
            }
            CellId::Folder(_) => {
                put(left, top)?.set_image(Some(&self.plate))?;
                let (columns, small, gap) = if cell.icons.len() <= look::FEW_ICONS {
                    (2, self.icon_sizes().few, look::FEW_GAP)
                } else {
                    (3, self.icon_sizes().small, look::SMALL_GAP)
                };
                let small = small as f32;
                let step = small + self.px(gap);
                let first = ((size - (columns - 1) as f32 * step - small) / 2.0).round();
                for (at, key) in cell.icons.iter().enumerate() {
                    let child = put(
                        left + first + (at % columns) as f32 * step,
                        top + first + (at / columns) as f32 * step,
                    )?;
                    child.set_image(self.icons.image(key))?;
                    icons.push((key.clone(), child));
                }
            }
        }
        let text = self.fonts.layout_within(
            &cell.label,
            self.font(look::LABEL_SIZE, 400),
            (width - self.px(12.0)).max(1.0),
        )?;
        if text.width > 0.0 {
            let mut drawn = Ok(());
            let image = self.compositor.create_image(
                text.width.ceil() as u32 + 2,
                text.height.ceil() as u32,
                |canvas| drawn = canvas.draw_text(&text, 1.0, 0.0, style::TEXT_COLOR),
            )?;
            drawn?;
            put(
                -(image.width() as f32 / 2.0).round(),
                top + size + self.px(look::LABEL_GAP),
            )?
            .set_image(Some(&image))?;
        }
        Ok(Visual { layer, icons })
    }
}

/// A tile's layers.
pub(super) struct Visual {
    pub(super) layer: Layer,
    icons: Vec<(Key, Layer)>,
}

impl Visual {
    /// Shows an icon that has come.
    pub(super) fn set_icon(&self, key: &Key, image: &Image) -> platform::Result<()> {
        for (_, layer) in self.icons.iter().filter(|(of, _)| of == key) {
            layer.set_image(Some(image))?;
        }
        Ok(())
    }
}

struct Tile {
    cell: Cell,
    x: Spring,
    y: Spring,
    scale: Spring,
    shown: Spring,
    visual: Option<Visual>,
    /// Its layer is not where the springs say.
    moved: bool,
}

impl Tile {
    fn new(cell: Cell, at: (f32, f32), appears: bool) -> Self {
        let mut tile = Self {
            cell,
            x: Spring::new(at.0, look::TILE_SETTLE),
            y: Spring::new(at.1, look::TILE_SETTLE),
            scale: Spring::new(1.0, look::TILE_SETTLE),
            shown: Spring::new(1.0, look::TILE_SETTLE),
            visual: None,
            moved: true,
        };
        if appears {
            tile.appear();
        }
        tile
    }

    fn put(&mut self, at: (f32, f32)) {
        self.x = Spring::new(at.0, look::TILE_SETTLE);
        self.y = Spring::new(at.1, look::TILE_SETTLE);
        self.moved = true;
    }

    fn appear(&mut self) {
        self.shown = Spring::new(0.0, look::TILE_SETTLE);
        self.shown.set_target(1.0);
    }

    fn springs(&mut self) -> [&mut Spring; 4] {
        [&mut self.x, &mut self.y, &mut self.scale, &mut self.shown]
    }

    fn is_settled(&self) -> bool {
        [&self.x, &self.y, &self.scale, &self.shown]
            .iter()
            .all(|spring| spring.is_settled())
    }
}

pub(super) struct Board {
    pub(super) grid: Grid,
    /// Holds the strip; what is around the board moves, fades and clips this.
    pub(super) view: Layer,
    strip: Layer,
    highlight: Layer,
    tiles: Vec<Tile>,
    page: usize,
    /// The place on the strip, in pages.
    scroll: Spring,
    /// The tile that is being dragged, shown elsewhere.
    hidden: Option<usize>,
    selected: Option<usize>,
    pressed: Option<usize>,
    /// Something besides the springs changed.
    dirty: bool,
}

impl Board {
    pub(super) fn new(kit: &Kit, grid: Grid) -> platform::Result<Self> {
        let view = kit.compositor.create_layer()?;
        let strip = kit.compositor.create_layer()?;
        let highlight = kit.compositor.create_layer()?;
        highlight.set_image(Some(&kit.highlight))?;
        highlight.set_opacity(0.0)?;
        view.add(&strip)?;
        strip.add(&highlight)?;
        Ok(Self {
            grid,
            view,
            strip,
            highlight,
            tiles: Vec::new(),
            page: 0,
            scroll: Spring::new(0.0, look::PAGE_SETTLE),
            hidden: None,
            selected: None,
            pressed: None,
            dirty: true,
        })
    }

    pub(super) fn len(&self) -> usize {
        self.tiles.len()
    }

    pub(super) fn cell(&self, index: usize) -> Option<&Cell> {
        self.tiles.get(index).map(|tile| &tile.cell)
    }

    /// Whether there is a tile at `index`, not the room left on a page.
    pub(super) fn is_taken(&self, index: usize) -> bool {
        self.cell(index).is_some_and(|cell| !cell.is_blank())
    }

    /// The tile an arrow key leads to from the one at `from`, over the room left on a page.
    pub(super) fn step(&self, from: usize, across: i32, down: i32) -> usize {
        let grid = &self.grid;
        let next = grid.step(from, across, down, self.len());
        if self.is_taken(next) {
            return next;
        }
        let page = grid.page_of(next);
        let first = page * grid.per_page();
        let last = (first..next).rev().find(|&index| self.is_taken(index));
        match last {
            Some(last) if page != grid.page_of(from) => last,
            _ if across > 0 => {
                let beside = first + grid.per_page();
                if self.is_taken(beside) { beside } else { from }
            }
            Some(last) if last / grid.columns > from / grid.columns => last,
            _ => from,
        }
    }

    pub(super) fn page(&self) -> usize {
        self.page
    }

    pub(super) fn pages(&self) -> usize {
        self.grid.pages(self.tiles.len())
    }

    /// Shows `cells`: tiles that were here glide to their new places, new ones fade in.
    /// `hidden` is being dragged.
    pub(super) fn set(&mut self, cells: Vec<Cell>, hidden: Option<usize>) -> platform::Result<()> {
        let first = self.tiles.is_empty();
        let mut old: HashMap<CellId, Tile> = self
            .tiles
            .drain(..)
            .map(|tile| (tile.cell.id.clone(), tile))
            .collect();
        for (index, cell) in cells.into_iter().enumerate() {
            let at = place(&self.grid, index);
            let Some(mut tile) = old.remove(&cell.id) else {
                self.tiles.push(Tile::new(cell, at, !first));
                continue;
            };
            if tile.cell != cell {
                if let Some(visual) = tile.visual.take() {
                    self.strip.remove(&visual.layer)?;
                }
                tile.cell = cell;
            }
            if (tile.x.value() - at.0).abs() > self.grid.page / 2.0 {
                // From another page: it would fly across the whole screen.
                tile.put(at);
                tile.appear();
            } else {
                tile.x.set_target(at.0);
                tile.y.set_target(at.1);
            }
            tile.scale.set_target(1.0);
            tile.moved = true;
            self.tiles.push(tile);
        }
        for visual in old.into_values().filter_map(|tile| tile.visual) {
            self.strip.remove(&visual.layer)?;
        }
        self.hidden = hidden;
        self.selected = None;
        self.pressed = None;
        self.go_to(self.page);
        self.dirty = true;
        Ok(())
    }

    pub(super) fn go_to(&mut self, page: usize) {
        self.page = page.min(self.pages() - 1);
        self.scroll.set_target(self.page as f32);
        self.dirty = true;
    }

    /// Shows `page` at once.
    pub(super) fn jump_to(&mut self, page: usize) {
        self.go_to(page);
        self.scroll = Spring::new(self.page as f32, look::PAGE_SETTLE);
    }

    /// Moves the strip with the pointer, `by` pixels from the page; it resists past the ends.
    pub(super) fn drag_strip(&mut self, by: f32) {
        let page = self.page as f32;
        let last = (self.pages() - 1) as f32;
        let wanted = page - by / self.grid.page;
        let inside = wanted.clamp(0.0, last);
        self.scroll = Spring::new(inside + (wanted - inside) * 0.3, look::PAGE_SETTLE);
        self.scroll.set_target(self.scroll.value());
        self.dirty = true;
    }

    pub(super) fn select(&mut self, index: Option<usize>) {
        if self.selected != index {
            self.selected = index;
            self.dirty = true;
        }
    }

    pub(super) fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub(super) fn press(&mut self, index: Option<usize>) {
        if let Some(tile) = self.pressed.take().and_then(|old| self.tiles.get_mut(old)) {
            tile.scale.set_target(1.0);
        }
        self.pressed = index;
        if let Some(tile) = index.and_then(|index| self.tiles.get_mut(index)) {
            tile.scale.set_target(look::PRESSED_SCALE);
        }
    }

    /// The tile under a point of the view: on its icon or name, not the space around them.
    pub(super) fn tile_at(&self, x: f32, y: f32, scale: f32) -> Option<usize> {
        let (index, _) = self.grid.index_at(x, y, self.page)?;
        if !self.is_taken(index) {
            return None;
        }
        let (cx, cy) = self.grid.center(index);
        let across = (x - (cx - self.page as f32 * self.grid.page)).abs();
        let half = (look::ICON / 2.0 + look::HIGHLIGHT_ROOM) * scale;
        let top = cy - look::ICON_RISE * scale - half;
        let bottom = cy + (look::ICON / 2.0 + look::LABEL_GAP + 14.0) * scale;
        (across <= half && y >= top && y <= bottom).then_some(index)
    }

    /// Where a tile's middle is in the view when the strip is at rest.
    pub(super) fn middle(&self, index: usize) -> (f32, f32) {
        let (x, y) = self.grid.center(index);
        (x - self.page as f32 * self.grid.page, y)
    }

    /// Hides a tile that is dragged, shown elsewhere meanwhile.
    pub(super) fn hide(&mut self, index: usize) {
        self.hidden = Some(index);
        if let Some(tile) = self.tiles.get_mut(index) {
            tile.moved = true;
        }
        self.dirty = true;
    }

    /// Ends a drag: the tile shows again and glides to its place from a point of the view.
    pub(super) fn release(&mut self, from: (f32, f32)) {
        let scroll = self.scroll.value() * self.grid.page;
        if let Some(index) = self.hidden.take()
            && let Some(tile) = self.tiles.get_mut(index)
        {
            tile.put((from.0 + scroll, from.1));
            let to = place(&self.grid, index);
            tile.x.set_target(to.0);
            tile.y.set_target(to.1);
            tile.scale = Spring::new(look::LIFTED_SCALE, look::TILE_SETTLE);
            tile.scale.set_target(1.0);
        }
        self.dirty = true;
    }

    /// The icons that matter now: those on the page shown, then beside it.
    pub(super) fn wanted(&self) -> impl Iterator<Item = &Key> + Clone {
        let on = |page: Option<usize>| {
            let per_page = self.grid.per_page();
            let start = page.map_or(self.tiles.len(), |page| page * per_page);
            self.tiles
                .iter()
                .skip(start)
                .take(per_page)
                .flat_map(|tile| &tile.cell.icons)
        };
        on(Some(self.page))
            .chain(on(Some(self.page + 1)))
            .chain(on(self.page.checked_sub(1)))
    }

    /// The icons of the first page.
    pub(super) fn first_page(&self) -> impl Iterator<Item = &Key> {
        self.tiles
            .iter()
            .take(self.grid.per_page())
            .flat_map(|tile| &tile.cell.icons)
    }

    pub(super) fn set_icon(&mut self, key: &Key, image: &Image) -> platform::Result<()> {
        for visual in self.tiles.iter().filter_map(|tile| tile.visual.as_ref()) {
            visual.set_icon(key, image)?;
        }
        self.dirty = true;
        Ok(())
    }

    pub(super) fn is_settled(&self) -> bool {
        !self.dirty
            && self.scroll.is_settled()
            && self
                .tiles
                .iter()
                .all(|tile| tile.visual.is_none() || tile.is_settled())
    }

    /// The tiles are still moving to their places or the strip to its page.
    pub(super) fn is_moving(&self) -> bool {
        !self.scroll.is_settled()
            || self
                .tiles
                .iter()
                .any(|tile| tile.visual.is_some() && !tile.is_settled())
    }

    /// Advances by `dt`, draws what is missing until `until`, and moves the layers. With
    /// `still` nothing on the screen moves, and there is time for the pages beside.
    pub(super) fn frame(
        &mut self,
        kit: &Kit,
        dt: Duration,
        until: Instant,
        still: bool,
    ) -> platform::Result<()> {
        self.scroll.step(dt);
        for tile in &mut self.tiles {
            if tile.is_settled() {
                continue;
            }
            tile.moved = true;
            let seen = tile.visual.is_some();
            for spring in tile.springs() {
                if seen {
                    spring.step(dt);
                } else {
                    // Nobody sees it move.
                    *spring = Spring::new(spring.target(), look::TILE_SETTLE);
                }
            }
        }
        self.dirty = self.draw_missing(kit, until, still)?;
        self.strip.set_transform(Transform::translate(
            -(self.scroll.value() * self.grid.page).round(),
            0.0,
        ))?;
        for (index, tile) in self.tiles.iter_mut().enumerate() {
            let Some(visual) = tile.visual.as_ref().filter(|_| tile.moved) else {
                continue;
            };
            let shown = tile.shown.value();
            let scale = tile.scale.value() * (0.85 + 0.15 * shown);
            visual.layer.set_transform(Transform {
                scale_x: scale,
                scale_y: scale,
                x: tile.x.value(),
                y: tile.y.value(),
            })?;
            let hidden = self.hidden == Some(index);
            visual.layer.set_opacity(if hidden { 0.0 } else { shown })?;
            tile.moved = false;
        }
        self.place_highlight(kit)
    }

    /// Draws the tiles of the page shown, then, when `still`, those of the pages beside it;
    /// drops those further away. Returns whether some are left for the next frame.
    fn draw_missing(&mut self, kit: &Kit, until: Instant, still: bool) -> platform::Result<bool> {
        let per_page = self.grid.per_page();
        let mut more = false;
        let shown = self.page * per_page;
        let count = self.tiles.len();
        // The page shown first, then the rest.
        let own = shown.min(count)..(shown + per_page).min(count);
        let order = own
            .clone()
            .chain((0..count).filter(|index| !own.contains(index)));
        for index in order {
            let tile = &mut self.tiles[index];
            let away = (index / per_page).abs_diff(self.page);
            if away > 1 {
                if self.scroll.is_settled()
                    && let Some(visual) = tile.visual.take()
                {
                    self.strip.remove(&visual.layer)?;
                }
                continue;
            }
            if tile.visual.is_some() || tile.cell.is_blank() {
                continue;
            }
            if (away == 1 && !still) || Instant::now() >= until {
                more = true;
                continue;
            }
            let visual = kit.draw(&tile.cell, self.grid.cell.0)?;
            self.strip.add(&visual.layer)?;
            tile.visual = Some(visual);
            tile.moved = true;
        }
        Ok(more)
    }

    fn place_highlight(&self, kit: &Kit) -> platform::Result<()> {
        let Some(index) = self.selected.filter(|index| *index < self.tiles.len()) else {
            return self.highlight.set_opacity(0.0);
        };
        let (x, y) = place(&self.grid, index);
        let half = (kit.highlight.width() as f32 / 2.0).round();
        self.highlight.set_transform(Transform::translate(
            x - half,
            y - kit.px(look::ICON_RISE) - half,
        ))?;
        self.highlight.set_opacity(1.0)
    }
}

/// A cell's middle on whole pixels, so names stay sharp.
fn place(grid: &Grid, index: usize) -> (f32, f32) {
    let (x, y) = grid.center(index);
    (x.round(), y.round())
}
