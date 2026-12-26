//! The notification area at the right end of the dock (ADR 0006), as pure layout: the arrow
//! that opens the hidden icons, the icons kept shown, the keyboard layout, the network, the
//! sound, the battery, quick settings, a newer version of the dock and the clock, left to right;
//! and the grid of hidden icons above the arrow.

use super::style;

/// What a slot of the notification area holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// Opens and closes the hidden icons.
    Arrow,
    /// The shown entry at this index.
    Tray(usize),
    /// The keyboard layout in use.
    Language,
    /// How busy the PC is.
    Load,
    /// Opens Windows' list of networks.
    Network,
    Sound,
    Battery,
    /// Opens Windows' panel with all of them.
    QuickSettings,
    /// A newer version is out.
    Update,
    Clock,
}

/// A slot, in DIPs from the notification area's left edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Slot {
    pub(crate) part: Part,
    pub(crate) left: f32,
    pub(crate) width: f32,
}

impl Slot {
    pub(crate) fn center(&self) -> f32 {
        self.left + self.width / 2.0
    }
}

/// A place for a tray icon: an icon, by its index in the host's list, or the gap where a
/// dragged icon would land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entry {
    Icon(usize),
    Gap,
}

/// The widths of the texts in the area, in DIPs.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Widths {
    /// The keyboard layout's name; 0 when it is not known, and then it has no slot.
    pub(crate) language: f32,
    /// The charge and the battery's sign; 0 without a battery, and then it has no slot.
    pub(crate) battery: f32,
    /// Whether the load shows.
    pub(crate) load: bool,
    /// Whether the sign of a newer version shows.
    pub(crate) update: bool,
    pub(crate) clock: f32,
}

/// The slots for `shown` tray entries and texts `widths` wide, and the total width.
pub(crate) fn arrange(shown: usize, widths: Widths) -> (Vec<Slot>, f32) {
    let mut slots = Vec::with_capacity(shown + 8);
    let mut x = style::PANEL_PADDING;
    let mut push = |part, width| {
        slots.push(Slot {
            part,
            left: x,
            width,
        });
        x += width;
    };
    push(Part::Arrow, style::ARROW_SLOT);
    for index in 0..shown {
        push(Part::Tray(index), style::PANEL_SLOT);
    }
    if widths.language > 0.0 {
        push(
            Part::Language,
            widths.language + 2.0 * style::STATUS_PADDING,
        );
    }
    if widths.load {
        push(Part::Load, style::PANEL_SLOT);
    }
    push(Part::Network, style::PANEL_SLOT);
    push(Part::Sound, style::PANEL_SLOT);
    if widths.battery > 0.0 {
        push(Part::Battery, widths.battery + 2.0 * style::STATUS_PADDING);
    }
    push(Part::QuickSettings, style::PANEL_SLOT);
    if widths.update {
        push(Part::Update, style::PANEL_SLOT);
    }
    push(
        Part::Clock,
        widths.clock.max(0.0) + 2.0 * style::CLOCK_PADDING,
    );
    (slots, x + style::PANEL_PADDING)
}

/// The slot under `x` DIPs from the left edge.
pub(crate) fn slot_at(slots: &[Slot], x: f32) -> Option<usize> {
    slots
        .iter()
        .position(|slot| x >= slot.left && x < slot.left + slot.width)
}

/// Where among `shown` entries an icon dropped `from_right` DIPs left of the area's right
/// edge lands, with texts `widths` wide. Measured from the right edge, which stays put while
/// the area widens to make room.
pub(crate) fn insertion(shown: usize, widths: Widths, from_right: f32) -> usize {
    let (slots, width) = arrange(shown, widths);
    slots
        .iter()
        .filter(|slot| matches!(slot.part, Part::Tray(_)))
        .filter(|slot| width - slot.center() > from_right)
        .count()
}

/// The hidden icons: up to `OVERFLOW_COLUMNS` a row, centred, and under them the footer that
/// opens the dock's settings. In DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Grid {
    pub(crate) count: usize,
    pub(crate) columns: usize,
    pub(crate) rows: usize,
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// Room left of the first column, so a narrow grid is centred over the footer.
    inset: f32,
}

impl Grid {
    /// The grid for `count` entries. Without any it keeps one row, for the hint that says
    /// what the area is for.
    pub(crate) fn new(count: usize) -> Self {
        let columns = count.clamp(1, style::OVERFLOW_COLUMNS);
        let rows = count.div_ceil(columns).max(1);
        let cells = if count == 0 {
            style::OVERFLOW_EMPTY_WIDTH
        } else {
            columns as f32 * style::OVERFLOW_CELL
        };
        let inner = cells.max(style::OVERFLOW_FOOTER_WIDTH);
        Self {
            count,
            columns,
            rows,
            width: inner + 2.0 * style::OVERFLOW_PADDING,
            height: rows as f32 * style::OVERFLOW_CELL
                + style::OVERFLOW_FOOTER
                + 2.0 * style::OVERFLOW_PADDING,
            inset: (inner - cells) / 2.0,
        }
    }

    /// The center of entry `index`, from the grid's top-left corner.
    pub(crate) fn center(&self, index: usize) -> (f32, f32) {
        let column = (index % self.columns) as f32;
        let row = (index / self.columns) as f32;
        (
            style::OVERFLOW_PADDING + self.inset + (column + 0.5) * style::OVERFLOW_CELL,
            style::OVERFLOW_PADDING + (row + 0.5) * style::OVERFLOW_CELL,
        )
    }

    /// The entry under a point given from the grid's top-left corner.
    pub(crate) fn cell_at(&self, x: f32, y: f32) -> Option<usize> {
        let column = (x - style::OVERFLOW_PADDING - self.inset) / style::OVERFLOW_CELL;
        let row = (y - style::OVERFLOW_PADDING) / style::OVERFLOW_CELL;
        if column < 0.0 || row < 0.0 || column >= self.columns as f32 || row >= self.rows as f32 {
            return None;
        }
        let index = row as usize * self.columns + column as usize;
        (index < self.count).then_some(index)
    }

    /// The footer's top and bottom edges.
    pub(crate) fn footer(&self) -> (f32, f32) {
        let top = style::OVERFLOW_PADDING + self.rows as f32 * style::OVERFLOW_CELL;
        (top, top + style::OVERFLOW_FOOTER)
    }

    /// Whether a point is on the footer.
    pub(crate) fn on_footer(&self, x: f32, y: f32) -> bool {
        let (top, bottom) = self.footer();
        y >= top
            && y < bottom
            && x >= style::OVERFLOW_PADDING
            && x < self.width - style::OVERFLOW_PADDING
    }
}

/// Splits icons, given by their lasting names, into the ones kept shown, in the order of
/// `shown`, and the rest, by name. Programs add their icons in whatever order they answer, so
/// the names keep the hidden ones in the same places from one start to the next. Icons
/// without a name stay hidden, after the rest.
pub(crate) fn split(names: &[Option<String>], shown: &[String]) -> (Vec<usize>, Vec<usize>) {
    let kept: Vec<usize> = shown
        .iter()
        .filter_map(|name| names.iter().position(|n| n.as_ref() == Some(name)))
        .collect();
    let mut hidden: Vec<usize> = (0..names.len()).filter(|i| !kept.contains(i)).collect();
    // `None` sorts first; the nameless go last.
    hidden.sort_by_key(|&i| (names[i].is_none(), names[i].as_deref()));
    (kept, hidden)
}

/// The new list of shown names, after the user arranged the icons now present into
/// `arranged`. Names of icons not present now keep their places relative to each other
/// after them, so an icon comes back shown when its program runs again.
pub(crate) fn rearranged(
    previous: &[String],
    present: &[String],
    arranged: Vec<String>,
) -> Vec<String> {
    let mut result = arranged;
    result.extend(
        previous
            .iter()
            .filter(|name| !present.contains(name))
            .cloned(),
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(clock: f32) -> Widths {
        Widths {
            clock,
            ..Widths::default()
        }
    }

    #[test]
    fn the_arrow_comes_first_and_the_clock_last() {
        let (slots, width) = arrange(2, clock(40.0));
        let parts: Vec<Part> = slots.iter().map(|s| s.part).collect();
        assert_eq!(
            parts,
            [
                Part::Arrow,
                Part::Tray(0),
                Part::Tray(1),
                Part::Network,
                Part::Sound,
                Part::QuickSettings,
                Part::Clock
            ]
        );
        let last = slots.last().unwrap();
        assert_eq!(width, last.left + last.width + style::PANEL_PADDING);
    }

    #[test]
    fn the_language_sits_before_the_network_when_known() {
        let widths = Widths {
            language: 16.0,
            clock: 40.0,
            ..Widths::default()
        };
        let (slots, _) = arrange(1, widths);
        let parts: Vec<Part> = slots.iter().map(|s| s.part).collect();
        assert_eq!(
            parts,
            [
                Part::Arrow,
                Part::Tray(0),
                Part::Language,
                Part::Network,
                Part::Sound,
                Part::QuickSettings,
                Part::Clock
            ]
        );
        assert!(
            !arrange(1, clock(40.0))
                .0
                .iter()
                .any(|s| s.part == Part::Language)
        );
    }

    #[test]
    fn the_battery_sits_next_to_the_sound_when_there_is_one() {
        let widths = Widths {
            battery: 50.0,
            ..clock(40.0)
        };
        let (slots, _) = arrange(0, widths);
        let parts: Vec<Part> = slots.iter().map(|s| s.part).collect();
        assert_eq!(
            parts,
            [
                Part::Arrow,
                Part::Network,
                Part::Sound,
                Part::Battery,
                Part::QuickSettings,
                Part::Clock
            ]
        );
    }

    #[test]
    fn slots_touch_without_overlap() {
        let (slots, _) = arrange(5, clock(33.0));
        for pair in slots.windows(2) {
            assert_eq!(pair[0].left + pair[0].width, pair[1].left);
        }
    }

    #[test]
    fn the_slot_under_a_point_is_found() {
        let (slots, width) = arrange(1, clock(40.0));
        assert_eq!(slot_at(&slots, style::PANEL_PADDING + 1.0), Some(0));
        assert_eq!(slot_at(&slots, 0.0), None);
        assert_eq!(slot_at(&slots, width), None);
    }

    #[test]
    fn a_drop_lands_between_the_icons_it_falls_between() {
        let (slots, width) = arrange(3, clock(40.0));
        let right_of = |part| {
            let slot = slots.iter().find(|s| s.part == part).unwrap();
            width - slot.center()
        };
        // Just right of the first icon's center: after it.
        assert_eq!(insertion(3, clock(40.0), right_of(Part::Tray(0)) - 1.0), 1);
        // Left of every icon: first.
        assert_eq!(insertion(3, clock(40.0), right_of(Part::Tray(0)) + 5.0), 0);
        // On the network: last.
        assert_eq!(insertion(3, clock(40.0), right_of(Part::Network)), 3);
        assert_eq!(insertion(0, clock(40.0), 10.0), 0);
    }

    #[test]
    fn the_grid_fills_rows_of_five() {
        let grid = Grid::new(7);
        assert_eq!((grid.columns, grid.rows), (5, 2));
        assert_eq!(Grid::new(3).columns, 3);
        let empty = Grid::new(0);
        assert_eq!((empty.columns, empty.rows), (1, 1));
        assert!(empty.width > style::OVERFLOW_CELL);
    }

    #[test]
    fn a_cell_is_found_from_its_center_and_nowhere_else() {
        let grid = Grid::new(7);
        for index in 0..7 {
            let (x, y) = grid.center(index);
            assert_eq!(grid.cell_at(x, y), Some(index));
        }
        let (x, y) = grid.center(4);
        // The second row has two icons; under the fifth column there is none.
        assert_eq!(grid.cell_at(x, y + style::OVERFLOW_CELL), None);
        assert_eq!(grid.cell_at(0.0, 0.0), None);
        assert_eq!(grid.cell_at(grid.width, y), None);
    }

    #[test]
    fn a_narrow_grid_is_centred_over_the_footer() {
        let grid = Grid::new(1);
        let (x, y) = grid.center(0);
        assert!((x - grid.width / 2.0).abs() < 0.01, "{x} of {}", grid.width);
        assert_eq!(grid.cell_at(x, y), Some(0));
        let (top, bottom) = grid.footer();
        assert!(top >= y + style::OVERFLOW_CELL / 2.0);
        assert!(grid.on_footer(grid.width / 2.0, (top + bottom) / 2.0));
        assert!(!grid.on_footer(grid.width / 2.0, y));
        assert_eq!(grid.cell_at(x, (top + bottom) / 2.0), None);
        assert_eq!(grid.height, bottom + style::OVERFLOW_PADDING);
    }

    #[test]
    fn shown_icons_follow_the_setting_and_the_rest_are_hidden() {
        let names = [
            Some("a".to_owned()),
            None,
            Some("d".to_owned()),
            Some("c".to_owned()),
            Some("b".to_owned()),
        ];
        let shown = ["c".to_owned(), "gone".to_owned(), "a".to_owned()];
        assert_eq!(split(&names, &shown), (vec![3, 0], vec![4, 2, 1]));
    }

    #[test]
    fn icons_not_running_keep_their_names() {
        let previous = ["a".to_owned(), "gone".to_owned(), "b".to_owned()];
        let present = ["a".to_owned(), "b".to_owned()];
        let arranged = vec!["b".to_owned(), "a".to_owned()];
        assert_eq!(
            rearranged(&previous, &present, arranged),
            ["b", "a", "gone"]
        );
    }
}
