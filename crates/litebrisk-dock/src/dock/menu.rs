//! A right-click menu as pure layout: rows of commands under each other. Lengths are in DIPs
//! from the menu's top-left corner.

use platform::apps::WindowId;
use platform::input::KeyboardLayout;
use platform::power::PowerMode;

use super::style::OVERFLOW_PADDING;

const ROW: f32 = 30.0;
/// Room for the hairline above a row that starts a group.
const SEPARATOR: f32 = 9.0;
/// Room left and right of a row's label, inside the padding.
const INSET: f32 = 10.0;
/// The column of check marks, in a menu that has any.
const MARKS: f32 = 22.0;
const MIN_WIDTH: f32 = 140.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// Pin or unpin the item of this name: the row may change while the menu is open.
    Keep(String),
    Remove(String),
    /// Brings a window to the front.
    Show(WindowId),
    /// Asks windows to close.
    Close(Vec<WindowId>),
    Exit,
    Layout(KeyboardLayout),
    PowerMode(PowerMode),
    /// Turns the sound off or back on.
    Mute(bool),
    /// Opens a page of Windows' settings.
    Settings(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    /// None for a line that only says something.
    pub(crate) command: Option<Command>,
    pub(crate) label: String,
    /// Shown with a check mark: the current choice.
    pub(crate) checked: bool,
    /// Starts a group: a hairline above it.
    pub(crate) separated: bool,
}

/// The most characters of a window's title in a menu.
const MAX_TITLE: usize = 48;
/// The most windows a menu lists.
const MAX_WINDOWS: usize = 12;

/// The rows for an app's windows: each by its title when there are several, and closing them.
pub(crate) fn window_rows(windows: &[(WindowId, String)]) -> (Vec<Row>, Option<Row>) {
    let listed = if windows.len() > 1 { windows } else { &[] };
    let rows = listed
        .iter()
        .take(MAX_WINDOWS)
        .map(|(window, title)| Row::new(Command::Show(*window), shortened(title)))
        .collect();
    let label = match windows.len() {
        0 => return (rows, None),
        1 => "Close window",
        _ => "Close all windows",
    };
    let all = windows.iter().map(|(window, _)| *window).collect();
    (rows, Some(Row::new(Command::Close(all), label)))
}

fn shortened(title: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        return "Untitled".into();
    }
    if title.chars().count() <= MAX_TITLE {
        return title.into();
    }
    let start: String = title.chars().take(MAX_TITLE - 1).collect();
    format!("{}…", start.trim_end())
}

impl Row {
    pub(crate) fn new(command: Command, label: impl Into<String>) -> Self {
        Self {
            command: Some(command),
            ..Self::note(label)
        }
    }

    /// A line that says something and cannot be chosen.
    pub(crate) fn note(label: impl Into<String>) -> Self {
        Self {
            command: None,
            label: label.into(),
            checked: false,
            separated: false,
        }
    }

    fn height(&self) -> f32 {
        if self.separated { ROW + SEPARATOR } else { ROW }
    }
}

/// The size for rows whose widest label is `label` wide.
pub(crate) fn size(rows: &[Row], label: f32) -> (f32, f32) {
    let width = 2.0 * (OVERFLOW_PADDING + INSET) + marks(rows) + label;
    let height = 2.0 * OVERFLOW_PADDING + rows.iter().map(Row::height).sum::<f32>();
    (width.ceil().max(MIN_WIDTH), height)
}

/// Where check marks and labels start.
pub(crate) fn columns(rows: &[Row]) -> (f32, f32) {
    let left = OVERFLOW_PADDING + INSET;
    (left, left + marks(rows))
}

fn marks(rows: &[Row]) -> f32 {
    if rows.iter().any(|row| row.checked) {
        MARKS
    } else {
        0.0
    }
}

/// The top and bottom edges of a row, without the room for its hairline.
pub(crate) fn span(rows: &[Row], index: usize) -> (f32, f32) {
    let bottom = OVERFLOW_PADDING + rows.iter().take(index + 1).map(Row::height).sum::<f32>();
    (bottom - ROW, bottom)
}

/// The height of the hairline above a row that starts a group.
pub(crate) fn separator(rows: &[Row], index: usize) -> f32 {
    span(rows, index).0 - SEPARATOR / 2.0
}

/// The row that can be chosen under a height, if any.
pub(crate) fn row_at(rows: &[Row], y: f32) -> Option<usize> {
    (0..rows.len()).find(|&index| {
        let (top, bottom) = span(rows, index);
        rows[index].command.is_some() && y >= top && y < bottom
    })
}

/// The row an arrow key moves to from `selected`: the next one that can be chosen, wrapping
/// around.
pub(crate) fn step(rows: &[Row], selected: Option<usize>, down: bool) -> Option<usize> {
    let count = rows.len();
    let first = match (selected, down) {
        (None, true) => 0,
        (None, false) => count.checked_sub(1)?,
        (Some(at), true) => at + 1,
        (Some(at), false) => at + count - 1,
    };
    (0..count)
        .map(|by| {
            if down {
                (first + by) % count
            } else {
                (first + count - by) % count
            }
        })
        .find(|&index| rows[index].command.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row> {
        let mut exit = Row::new(Command::Exit, "Exit");
        exit.separated = true;
        vec![Row::new(Command::Remove("app".into()), "Remove"), exit]
    }

    #[test]
    fn every_row_is_found_under_its_middle_and_fits() {
        let rows = rows();
        let (_, height) = size(&rows, 50.0);
        for index in 0..rows.len() {
            let (top, bottom) = span(&rows, index);
            assert_eq!(row_at(&rows, (top + bottom) / 2.0), Some(index));
            assert!(bottom <= height - OVERFLOW_PADDING);
        }
    }

    #[test]
    fn the_hairline_is_between_rows_and_takes_no_clicks() {
        let rows = rows();
        let line = separator(&rows, 1);
        assert!(line > span(&rows, 0).1 && line < span(&rows, 1).0);
        assert_eq!(row_at(&rows, line), None);
    }

    #[test]
    fn check_marks_take_room_only_when_there_are_any() {
        let mut rows = rows();
        let plain = columns(&rows);
        assert_eq!(plain.0, plain.1);
        rows[0].checked = true;
        let marked = columns(&rows);
        assert!(marked.1 > marked.0);
        assert!(size(&rows, 200.0).0 >= marked.1 + 200.0);
    }

    #[test]
    fn arrows_wrap_around() {
        let rows = vec![Row::new(Command::Exit, "a"); 3];
        assert_eq!(step(&rows, None, true), Some(0));
        assert_eq!(step(&rows, None, false), Some(2));
        assert_eq!(step(&rows, Some(2), true), Some(0));
        assert_eq!(step(&rows, Some(0), true), Some(1));
        assert_eq!(step(&rows, Some(0), false), Some(2));
        assert_eq!(step(&rows, Some(2), false), Some(1));
        assert_eq!(step(&[], None, true), None);
    }

    #[test]
    fn long_titles_are_shortened_between_characters() {
        assert_eq!(shortened("  Notes "), "Notes");
        assert_eq!(shortened(""), "Untitled");
        let long = shortened(&"ё".repeat(200));
        assert_eq!(long.chars().count(), MAX_TITLE);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn a_note_cannot_be_chosen() {
        let mut rows = rows();
        rows.insert(0, Row::note("45%"));
        let (top, bottom) = span(&rows, 0);
        assert_eq!(row_at(&rows, (top + bottom) / 2.0), None);
        assert_eq!(step(&rows, None, true), Some(1));
        assert_eq!(step(&rows, Some(1), false), Some(2));
        assert_eq!(step(&[Row::note("alone")], None, true), None);
    }
}
