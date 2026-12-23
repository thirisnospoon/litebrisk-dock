//! The right-click menus, drawn in the dock's own window. While one is open it takes every
//! pointer and key event, and the row under it stays as it was when it opened.

use domain::spring::Spring;
use platform::PointPx;
use platform::apps::{self, WindowId};
use platform::compose::RectF;
use platform::text::Text;
use platform::window::{Button, Event, WindowRef};

use super::Dock;
use crate::dock::menu::{self, Command, Row};
use crate::dock::scene::{Area, MenuLook};
use crate::dock::style;

const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_UP: u16 = 0x26;
const VK_DOWN: u16 = 0x28;

/// The menu shown last; it keeps its rows while it fades out.
pub(super) struct Menu {
    rows: Vec<Row>,
    open: bool,
    pub(super) opening: Spring,
    /// The size, in DIPs.
    size: (f32, f32),
    /// The middle of what it belongs to, in client pixels.
    center: f32,
    /// Its bottom edge, in pixels above the window's: the window can grow at its top.
    above: f32,
    selected: Option<usize>,
    pressed: Option<usize>,
    /// The window that was in front, which gets the focus back.
    previous: Option<WindowId>,
}

impl Default for Menu {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            open: false,
            opening: Spring::new(0.0, style::OVERFLOW_SETTLE),
            size: (0.0, 0.0),
            center: 0.0,
            above: 0.0,
            selected: None,
            pressed: None,
            previous: None,
        }
    }
}

impl Dock {
    /// Shows `rows` centred on `center` with the bottom edge just above `top`, both in client
    /// pixels.
    pub(super) fn open_menu(&mut self, window: WindowRef, rows: Vec<Row>, center: f32, top: f32) {
        let scale = self.geometry.scale;
        let Some(label) = rows
            .iter()
            .map(|row| Some(self.notifications.text(&row.label, scale)?.width / scale))
            .try_fold(0.0, |widest: f32, width| Some(widest.max(width?)))
        else {
            self.log
                .warn(format_args!("the menu's text could not be laid out"));
            return;
        };
        self.close_previews(window);
        // Taken before the dock comes to the front.
        let previous = apps::foreground();
        self.close_overflow(window);
        let height = self.geometry.window.height() as f32;
        self.menu = Menu {
            open: true,
            size: menu::size(&rows, label),
            rows,
            center,
            above: height - top + (style::OVERFLOW_GAP * scale).round(),
            previous,
            ..Menu::default()
        };
        self.menu.opening.set_target(1.0);
        // Active, the window hears when the user turns elsewhere, and gets the keys.
        self.set_activatable(window, true);
        if !window.activate() {
            self.log
                .warn(format_args!("the menu could not take the focus"));
        }
        // The window may have to grow for it.
        self.relayout(window);
        self.draw_menu();
    }

    /// Closes the menu. `refocus` gives the focus back to the window that had it; not when
    /// the user has already turned to another.
    fn close_menu(&mut self, window: WindowRef, refocus: bool) {
        if !self.menu.open {
            return;
        }
        self.menu.open = false;
        self.menu.opening.set_target(0.0);
        if refocus
            && let Some(previous) = self.menu.previous
            && apps::is_user_window(previous)
        {
            apps::activate(previous);
        }
        // The pointer may have left while the menu was open; if not, its next move tells.
        self.inside = false;
        self.pointer = None;
        self.hover.set_target(0.0);
        self.set_hover(window, None);
        self.apply_hit_region(window);
        self.dirty = true;
    }

    /// Closes a menu that offers power modes: they are for a power source not in use any more.
    pub(super) fn close_power_menu(&mut self, window: WindowRef) {
        let offers = |row: &Row| matches!(row.command, Some(Command::PowerMode(_)));
        if self.menu.rows.iter().any(offers) {
            self.close_menu(window, true);
        }
    }

    pub(super) fn menu_is_open(&self) -> bool {
        self.menu.open
    }

    /// The room the menu needs above the dock's background, in DIPs.
    pub(super) fn menu_room(&self, scale: f32) -> f32 {
        if self.menu.open {
            self.menu.size.1 + (self.menu.above - self.geometry.reserve as f32).max(0.0) / scale
        } else {
            0.0
        }
    }

    /// The menu's rectangle in client pixels, kept inside the dock's side margins.
    pub(super) fn menu_rect(&self) -> RectF {
        let scale = self.geometry.scale;
        let width = (self.menu.size.0 * scale).round();
        let margin = (style::SIDE_MARGIN * scale).round();
        let left = (self.menu.center - width / 2.0)
            .min(self.geometry.window.width() as f32 - margin - width)
            .max(margin)
            .round();
        let bottom = (self.geometry.window.height() as f32 - self.menu.above).round();
        RectF {
            left,
            top: bottom - (self.menu.size.1 * scale).round(),
            right: left + width,
            bottom,
        }
    }

    /// Moves the menu for this frame.
    pub(super) fn place_menu(&self) -> platform::Result<()> {
        let Some(scene) = &self.scene else {
            return Ok(());
        };
        let rect = self.menu_rect();
        scene.place_menu(
            rect.left,
            rect.top,
            self.menu.opening.value(),
            self.geometry.scale,
        )
    }

    /// Draws the open menu into the scene.
    pub(super) fn draw_menu(&mut self) {
        if !self.menu.open {
            return;
        }
        let scale = self.geometry.scale;
        let labels: Option<Vec<Text>> = self
            .menu
            .rows
            .iter()
            .map(|row| self.notifications.text(&row.label, scale))
            .collect();
        let check = self.notifications.glyph(style::CHECK_GLYPH, scale);
        let (Some(scene), Some(labels), Some(check)) = (&mut self.scene, labels, check) else {
            return;
        };
        let look = MenuLook {
            size: self.menu.size,
            rows: &self.menu.rows,
            labels: &labels,
            check: &check,
        };
        if let Err(error) = scene.set_menu(&look, scale) {
            self.log.warn(format_args!("{error}"));
        }
        self.show_selected();
    }

    fn show_selected(&mut self) {
        let rect = self.menu.selected.map(|index| {
            let (top, bottom) = menu::span(&self.menu.rows, index);
            self.row_highlight(self.menu.size.0, top, bottom)
        });
        if let Some(scene) = &self.scene
            && let Err(error) = scene.set_highlight(
                Area::Menu,
                rect,
                self.menu.pressed.is_some(),
                self.geometry.scale,
            )
        {
            self.log.warn(format_args!("{error}"));
        }
        self.dirty = true;
    }

    fn select(&mut self, selected: Option<usize>) {
        if self.menu.selected != selected {
            self.menu.selected = selected;
            self.show_selected();
        }
    }

    /// Whether a client point is on the menu, and on which row.
    fn menu_hit(&self, point: PointPx) -> Option<Option<usize>> {
        let rect = self.menu_rect();
        let (x, y) = (point.x as f32, point.y as f32);
        let inside = x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;
        inside.then(|| menu::row_at(&self.menu.rows, (y - rect.top) / self.geometry.scale))
    }

    /// Handles an event while a menu is open. False when the rest of the dock should see it.
    pub(super) fn menu_event(&mut self, window: WindowRef, event: &Event) -> bool {
        if !self.menu.open {
            return false;
        }
        match *event {
            Event::PointerMove(point) => {
                let row = self.menu_hit(point).flatten();
                self.select(row);
                true
            }
            Event::PointerLeave => {
                self.menu.pressed = None;
                self.select(None);
                true
            }
            Event::ButtonDown(button, point) => {
                if let Some(row) = self.menu_hit(point) {
                    self.menu.pressed = row;
                    self.menu.selected = row;
                    self.show_selected();
                    return true;
                }
                // A left click beside the menu only closes it; a right click opens another.
                self.close_menu(window, button == Button::Left);
                button == Button::Left
            }
            Event::ButtonUp(_, point) => {
                let pressed = self.menu.pressed.take();
                let row = self.menu_hit(point).flatten();
                if row.is_some() && row == pressed {
                    self.choose(window, row);
                } else {
                    self.show_selected();
                }
                true
            }
            Event::Key(VK_ESCAPE) => {
                self.close_menu(window, true);
                true
            }
            Event::Key(VK_RETURN) => {
                let selected = self.menu.selected;
                self.choose(window, selected);
                true
            }
            Event::Key(key @ (VK_UP | VK_DOWN)) => {
                let next = menu::step(&self.menu.rows, self.menu.selected, key == VK_DOWN);
                self.select(next);
                true
            }
            Event::Key(_) => true,
            // The notification area closes what it has open too. The scale can change with
            // the display, and the menu's place with it.
            Event::Deactivated | Event::DpiChanged | Event::DisplayChanged => {
                self.close_menu(window, false);
                false
            }
            _ => false,
        }
    }

    fn choose(&mut self, window: WindowRef, row: Option<usize>) {
        let Some(command) = row
            .and_then(|index| self.menu.rows.get(index))
            .and_then(|row| row.command.clone())
        else {
            return;
        };
        let target = self.menu.previous;
        // Going back to the window before would take the right to bring another one forward.
        self.close_menu(window, !matches!(command, Command::Show(_)));
        match command {
            Command::Exit => self.exit(),
            Command::Keep(name) => {
                if let Some(index) = self.items.iter().position(|item| item.name == name) {
                    self.keep(window, index);
                }
            }
            Command::Remove(name) => {
                if let Some(index) = self.items.iter().position(|item| item.name == name) {
                    self.remove(window, index);
                }
            }
            Command::Show(target) => apps::activate(target),
            Command::Close(windows) => self.close_windows(&windows),
            Command::Layout(layout) => self.switch_language(window, target, layout),
            Command::PowerMode(mode) => self.set_power_mode(mode),
            Command::Mute(muted) => self.mute(muted),
            Command::Settings(page) => self.open_settings_page(page),
        }
    }
}
