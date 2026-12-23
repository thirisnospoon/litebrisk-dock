//! A right-click menu as pure layout: rows of commands under each other. Lengths are in DIPs
//! from the menu's top-left corner.

use std::path::PathBuf;

use platform::apps::WindowId;
use platform::compose::RectF;
use platform::input::KeyboardLayout;
use platform::power::PowerMode;
use platform::sound::Source;

use super::file_labels::labels;
use super::style::OVERFLOW_PADDING;

const ROW: f32 = 30.0;
/// Room for the hairline above a row that starts a group.
const SEPARATOR: f32 = 9.0;
/// Room left and right of a row's label, inside the padding.
const INSET: f32 = 10.0;
/// The column of check marks, in a menu that has any.
const MARKS: f32 = 22.0;
const MIN_WIDTH: f32 = 140.0;
/// A row with a slider: its label and value on a line, the track under them.
const LEVEL_ROW: f32 = 50.0;
const LEVEL_LINE: f32 = 30.0;
const LEVEL_TRACK: f32 = 36.0;
const LEVEL_WIDTH: f32 = 260.0;
/// The square button at the right end of a level, and the room between them.
const BUTTON: f32 = 32.0;
const BUTTON_GAP: f32 = 14.0;
/// Room for a level's value next to its label.
const LEVEL_VALUE: f32 = 64.0;
/// The most characters of a program's name beside its level.
const MAX_SOURCE: usize = 28;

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
    /// Keeps the PC from sleeping, or lets it again.
    KeepAwake(bool),
    /// Turns the sound off or back on.
    Mute(bool),
    /// Opens the item of this name.
    Open(String),
    /// Likewise, as administrator; Windows asks the user first.
    OpenElevated(String),
    /// Shows a program in its folder.
    Reveal(String),
    /// Asks Windows to empty the recycle bin.
    EmptyBin,
    /// Opens a page of Windows' settings.
    Settings(&'static str),
    Update(UpdateStep),
}

/// What the user can do about a newer version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateStep {
    Install,
    ShowPage,
    /// Not until the next check.
    Later,
    Skip,
    Cancel,
}

/// What a level is of: a volume, or the brightness of the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Channel {
    Device,
    Source(Source),
    Screen,
}

/// Something set with a slider in the row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Level {
    pub(crate) channel: Channel,
    pub(crate) percent: u8,
    pub(crate) muted: bool,
}

impl Level {
    pub(crate) fn value(&self) -> String {
        if self.muted {
            "Muted".into()
        } else {
            format!("{}%", self.percent)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    /// None for a line that only says something. Beside a level it is the command of a button.
    pub(crate) command: Option<Command>,
    pub(crate) label: String,
    pub(crate) level: Option<Level>,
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

/// The rows for a pinned app's windows on other virtual desktops; choosing one goes there.
pub(crate) fn elsewhere_rows(windows: &[(WindowId, String)]) -> Vec<Row> {
    if windows.is_empty() {
        return Vec::new();
    }
    let note = Row {
        separated: true,
        ..Row::note("On another desktop")
    };
    let rows = windows
        .iter()
        .take(MAX_WINDOWS)
        .map(|(window, title)| Row::new(Command::Show(*window), shortened(title)));
    std::iter::once(note).chain(rows).collect()
}

/// The rows for what an app opened last, under a heading.
pub(crate) fn recent_rows(files: &[PathBuf]) -> Vec<Row> {
    let mut rows: Vec<Row> = labels(files)
        .iter()
        .zip(files)
        .filter_map(|(label, path)| {
            Some(Row::new(
                Command::Open(path.to_str()?.to_owned()),
                shortened(label),
            ))
        })
        .collect();
    if !rows.is_empty() {
        rows.insert(0, Row::note("Recent"));
    }
    rows
}

fn shortened(title: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        return "Untitled".into();
    }
    cut(title, MAX_TITLE)
}

fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.into();
    }
    let start: String = text.chars().take(most - 1).collect();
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
            level: None,
            checked: false,
            separated: false,
        }
    }

    pub(crate) fn level(level: Level, label: &str) -> Self {
        Self {
            level: Some(level),
            ..Self::note(cut(label.trim(), MAX_SOURCE))
        }
    }

    /// The same level with a button for `command` beside it.
    pub(crate) fn with_button(self, command: Command) -> Self {
        Self {
            command: Some(command),
            ..self
        }
    }

    fn has_button(&self) -> bool {
        self.level.is_some() && self.command.is_some()
    }

    /// Whether the pointer and the keys can stop at it.
    fn is_live(&self) -> bool {
        self.command.is_some() || self.level.is_some()
    }

    /// Without the room for the hairline above.
    fn inner_height(&self) -> f32 {
        if self.level.is_some() { LEVEL_ROW } else { ROW }
    }

    fn height(&self) -> f32 {
        self.inner_height() + if self.separated { SEPARATOR } else { 0.0 }
    }
}

/// The size for rows whose widest label is `label` wide.
pub(crate) fn size(rows: &[Row], label: f32) -> (f32, f32) {
    let mut width = 2.0 * (OVERFLOW_PADDING + INSET) + marks(rows) + label;
    if rows.iter().any(|row| row.level.is_some()) {
        width = (width + LEVEL_VALUE).max(LEVEL_WIDTH);
    }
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
    let height = rows.get(index).map_or(ROW, Row::inner_height);
    (bottom - height, bottom)
}

/// The middle of the line with a level's label and value, and of its track.
pub(crate) fn level_lines(rows: &[Row], index: usize) -> (f32, f32) {
    let (top, _) = span(rows, index);
    (top + LEVEL_LINE / 2.0, top + LEVEL_TRACK)
}

/// The left and right ends of a level's track in a menu this wide.
pub(crate) fn track(rows: &[Row], index: usize, width: f32) -> (f32, f32) {
    let right = width - OVERFLOW_PADDING - INSET;
    let button = if rows.get(index).is_some_and(Row::has_button) {
        BUTTON + BUTTON_GAP
    } else {
        0.0
    };
    (columns(rows).0, right - button)
}

/// The button beside a level, if the row has one.
pub(crate) fn button(rows: &[Row], index: usize, width: f32) -> Option<RectF> {
    rows.get(index).filter(|row| row.has_button())?;
    let (top, bottom) = span(rows, index);
    let right = width - OVERFLOW_PADDING - INSET;
    let top = (top + bottom - BUTTON) / 2.0;
    Some(RectF {
        left: right - BUTTON,
        top,
        right,
        bottom: top + BUTTON,
    })
}

/// The percent a point of the track stands for; past an end it is the end's.
pub(crate) fn percent_at(rows: &[Row], index: usize, width: f32, x: f32) -> u8 {
    let (left, right) = track(rows, index, width);
    (((x - left) / (right - left)).clamp(0.0, 1.0) * 100.0).round() as u8
}

/// The height of the hairline above a row that starts a group.
pub(crate) fn separator(rows: &[Row], index: usize) -> f32 {
    span(rows, index).0 - SEPARATOR / 2.0
}

/// The row that can be chosen under a height, if any.
pub(crate) fn row_at(rows: &[Row], y: f32) -> Option<usize> {
    (0..rows.len()).find(|&index| {
        let (top, bottom) = span(rows, index);
        rows[index].is_live() && y >= top && y < bottom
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
        .find(|&index| rows[index].is_live())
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
    fn windows_elsewhere_are_listed_under_a_note() {
        assert!(elsewhere_rows(&[]).is_empty());
        let window = platform::apps::foreground();
        let windows: Vec<_> = window
            .map(|w| (w, "Notes".to_owned()))
            .into_iter()
            .collect();
        let rows = elsewhere_rows(&windows);
        assert_eq!(rows.len(), windows.len() + usize::from(!windows.is_empty()));
        assert!(rows.first().is_none_or(|row| row.command.is_none()));
    }

    #[test]
    fn recent_files_come_under_a_heading() {
        assert!(recent_rows(&[]).is_empty());
        let rows = recent_rows(&[PathBuf::from(r"C:\a\plan.txt")]);
        let labels: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels, ["Recent", "plan.txt"]);
        assert_eq!(
            rows[1].command,
            Some(Command::Open(r"C:\a\plan.txt".into()))
        );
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
    fn a_level_is_set_along_its_track() {
        let level = Level {
            channel: Channel::Device,
            percent: 40,
            muted: false,
        };
        let mut rows = rows();
        rows.insert(0, Row::level(level, "Volume"));
        let (width, _) = size(&rows, 50.0);
        let (left, right) = track(&rows, 0, width);
        assert_eq!(percent_at(&rows, 0, width, left - 40.0), 0);
        assert_eq!(percent_at(&rows, 0, width, (left + right) / 2.0), 50);
        assert_eq!(percent_at(&rows, 0, width, right + 40.0), 100);
        let (line, track) = level_lines(&rows, 0);
        let (top, bottom) = span(&rows, 0);
        assert!(top < line && line < track && track < bottom);
        assert_eq!(row_at(&rows, track), Some(0));
        assert_eq!(span(&rows, 1).0, bottom);
        assert_eq!(step(&rows, None, true), Some(0));
    }

    #[test]
    fn a_button_stands_beside_the_track_of_its_level_only() {
        let level = |channel| Level {
            channel,
            percent: 40,
            muted: false,
        };
        let rows = [
            Row::level(level(Channel::Device), "Volume").with_button(Command::Mute(true)),
            Row::level(level(Channel::Source(Source::System)), "System sounds"),
        ];
        let (width, _) = size(&rows, 80.0);
        let button = button(&rows, 0, width).unwrap();
        let (top, bottom) = span(&rows, 0);
        assert!(top <= button.top && button.bottom <= bottom);
        assert!(track(&rows, 0, width).1 < button.left);
        assert_eq!(track(&rows, 1, width).1, button.right);
        assert!(super::button(&rows, 1, width).is_none());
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
