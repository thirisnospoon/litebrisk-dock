//! How the launchpad looks and moves. Lengths are in DIPs.

use std::time::Duration;

use platform::compose::Color;

/// Behind the softened wallpaper, and in its place while that is read. Opaque: the desktop would
/// show through it as sharp as it is.
pub(super) const BACKDROP: Color = Color::rgba(22, 22, 28, 1.0);
/// Space on each side of the grid: a share of the screen's width, and the least.
pub(super) const SIDE_SHARE: f32 = 0.07;
pub(super) const SIDE_LEAST: f32 = 40.0;
/// The search field, and where the grid begins under it.
pub(super) const FIELD_TOP: f32 = 44.0;
pub(super) const FIELD: (f32, f32) = (320.0, 38.0);
pub(super) const GRID_TOP: f32 = 108.0;
/// Room for the page dots under the grid.
pub(super) const GRID_BOTTOM: f32 = 46.0;
pub(super) const CELL: (f32, f32) = (148.0, 136.0);
/// The most columns and rows; more leave no room around the icons on a wide screen.
pub(super) const MOST: (usize, usize) = (8, 6);

pub(super) const ICON: f32 = 68.0;
/// How far the icon's middle is above the cell's, for the name under it.
pub(super) const ICON_RISE: f32 = 13.0;
pub(super) const LABEL_GAP: f32 = 11.0;
pub(super) const LABEL_SIZE: f32 = 12.5;
/// A folder shows its first programs in three rows of three.
pub(super) const SMALL_ICONS: usize = 9;
pub(super) const SMALL_ICON: f32 = 16.0;
pub(super) const SMALL_GAP: f32 = 4.0;
/// With no more than this many it shows them larger, in two rows of two.
pub(super) const FEW_ICONS: usize = 4;
pub(super) const FEW_ICON: f32 = 24.0;
pub(super) const FEW_GAP: f32 = 6.0;
pub(super) const PLATE: Color = Color::rgba(255, 255, 255, 0.16);
pub(super) const PLATE_RADIUS: f32 = 16.0;
/// Shown where an icon has not come yet.
pub(super) const PLACEHOLDER: Color = Color::rgba(255, 255, 255, 0.06);
/// Behind the chosen program: this much wider than its icon on each side.
pub(super) const HIGHLIGHT_ROOM: f32 = 10.0;

pub(super) const FIELD_FILL: Color = Color::rgba(255, 255, 255, 0.10);
pub(super) const FIELD_EDGE: Color = Color::rgba(255, 255, 255, 0.14);
pub(super) const FIELD_TEXT: f32 = 14.0;
pub(super) const SEARCH_GLYPH: &str = "\u{E721}";
pub(super) const DOT: f32 = 7.0;
pub(super) const DOT_STEP: f32 = 20.0;
pub(super) const DOT_OPACITY: f32 = 0.32;

/// The round buttons in the corner: the account, Windows' settings and power.
pub(super) const CORNER: f32 = 40.0;
pub(super) const CORNER_MARGIN: f32 = 24.0;
pub(super) const CORNER_GAP: f32 = 12.0;
pub(super) const CORNER_GLYPH_SIZE: f32 = 16.0;
pub(super) const CORNER_OPACITY: f32 = 0.7;
pub(super) const POWER_GLYPH: &str = "\u{E7E8}";
pub(super) const SETTINGS_GLYPH: &str = "\u{E713}";
pub(super) const PERSON_GLYPH: &str = "\u{E77B}";
/// The most room for the title of a menu.
pub(super) const MENU_TITLE: f32 = 220.0;
/// What a sum comes to, between the search field and the grid.
pub(super) const ANSWER_TOP: f32 = 88.0;

/// An open folder: its cells, the room around them and for its name.
pub(super) const FOLDER_CELL: (f32, f32) = (136.0, 130.0);
pub(super) const FOLDER_MOST: (usize, usize) = (5, 3);
pub(super) const FOLDER_ROOM: f32 = 24.0;
pub(super) const FOLDER_TITLE: f32 = 66.0;
pub(super) const FOLDER_BOTTOM: f32 = 34.0;
pub(super) const FOLDER_RADIUS: f32 = 22.0;
/// The menu of a program: its row, the room beside its label and around the row.
pub(super) const MENU_ROW: f32 = 30.0;
pub(super) const MENU_INSET: f32 = 12.0;
pub(super) const MENU_ROOM: f32 = 6.0;
pub(super) const TITLE: (f32, f32) = (280.0, 36.0);
pub(super) const TITLE_SIZE: f32 = 18.0;
/// What is left of the grid's light behind an open folder.
pub(super) const BEHIND: f32 = 0.22;

pub(super) const OPEN_SETTLE: Duration = Duration::from_millis(280);
pub(super) const CLOSE_SETTLE: Duration = Duration::from_millis(190);
pub(super) const PAGE_SETTLE: Duration = Duration::from_millis(420);
pub(super) const TILE_SETTLE: Duration = Duration::from_millis(300);
pub(super) const FOLDER_SETTLE: Duration = Duration::from_millis(300);
/// The grid comes from this much closer to the viewer.
pub(super) const OPEN_SCALE: f32 = 0.06;
pub(super) const PRESSED_SCALE: f32 = 0.92;
pub(super) const LIFTED_SCALE: f32 = 1.12;

/// How long a dragged icon rests beside another before they make room for it.
pub(super) const REST: Duration = Duration::from_millis(130);
/// How long it rests at the side of the screen before the page turns.
pub(super) const TURN: Duration = Duration::from_millis(550);
pub(super) const TURN_EDGE: f32 = 36.0;
