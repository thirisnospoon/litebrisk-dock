//! The right-click menus, drawn in the dock's own window. While one is open it takes every
//! pointer and key event, and the row under it stays as it was when it opened.

use std::path::PathBuf;

use domain::apps::AppKey;
use platform::PointPx;
use platform::apps::{self, WindowId};
use platform::compose::RectF;
use platform::jump_list::JumpList;
use platform::recent_files::OpenedBy;
use platform::text::Text;
use platform::window::{Button, Event, WindowRef};

use super::Dock;
use crate::dock::menu::{self, Channel, Command, Level, Row};
use crate::dock::scene::{Area, MenuLook};
use crate::dock::status;
use crate::dock::style;
use crate::dock::unfold::Unfold;
use crate::dock::worker::Job;

const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
/// How far an arrow key moves a level, in percent.
const LEVEL_STEP: u8 = 2;

/// The menu shown last; it keeps its rows while it fades out.
pub(super) struct Menu {
    rows: Vec<Row>,
    /// The item whose app was asked what it offers.
    item: Option<String>,
    open: bool,
    pub(super) opening: Unfold,
    /// The size, in DIPs.
    size: (f32, f32),
    /// The middle of what it belongs to, in client pixels.
    center: f32,
    /// Its bottom edge, in pixels above the window's: the window can grow at its top.
    above: f32,
    selected: Option<usize>,
    pressed: Option<usize>,
    /// The pointer is on the button of the selected row.
    on_button: bool,
    /// The level that follows the pointer.
    dragged: Option<usize>,
    /// A level changed and is drawn with the next frame.
    stale: bool,
    /// The window that was in front, which gets the focus back.
    previous: Option<WindowId>,
}

impl Default for Menu {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            item: None,
            open: false,
            opening: Unfold::default(),
            size: (0.0, 0.0),
            center: 0.0,
            above: 0.0,
            selected: None,
            pressed: None,
            on_button: false,
            dragged: None,
            stale: false,
            previous: None,
        }
    }
}

impl Dock {
    /// Shows `rows` centred on `center` with the bottom edge just above `top`, both in client
    /// pixels.
    pub(super) fn open_menu(&mut self, window: WindowRef, rows: Vec<Row>, center: f32, top: f32) {
        let scale = self.geometry.scale;
        let Some(label) = self.widest_label(&rows) else {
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
        self.menu.opening.open();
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

    /// Asks for what the app of the open menu offers, and whose files to list.
    pub(super) fn ask_offers(&mut self, name: String, by: Option<OpenedBy>, key: AppKey) {
        if self.menu.open {
            self.menu.item = Some(name.clone());
            self.submit(Job::Offers { name, by, key });
        }
    }

    /// Adds the app's own actions and the recent files above the rows of the menu they were
    /// asked for, which stay where they are.
    pub(super) fn offers_answered(
        &mut self,
        window: WindowRef,
        name: &str,
        recent: platform::Result<Vec<PathBuf>>,
        list: platform::Result<JumpList>,
    ) {
        let files = self.or_none(recent);
        let list = self.or_none(list);
        if !self.menu.open || self.menu.item.as_deref() != Some(name) {
            return;
        }
        let scale = self.geometry.scale;
        let room = (self.geometry.monitor.height() as f32 - self.menu.above) / scale
            - self.menu.size.1
            - style::OVERFLOW_GAP;
        let mut rows = menu::offered_rows(&list, &files, &self.menu.rows, room);
        let added = rows.len();
        if added == 0 {
            return;
        }
        self.menu.item = None;
        if let Some(first) = self.menu.rows.first_mut() {
            first.separated = true;
        }
        rows.append(&mut self.menu.rows);
        let Some(label) = self.widest_label(&rows) else {
            return;
        };
        self.menu.size = menu::size(&rows, label);
        self.menu.rows = rows;
        let moved = |row: Option<usize>| row.map(|row| row + added);
        self.menu.selected = moved(self.menu.selected);
        self.menu.pressed = moved(self.menu.pressed);
        self.relayout(window);
        self.draw_menu();
    }

    fn or_none<T: Default>(&self, answer: platform::Result<T>) -> T {
        answer.unwrap_or_else(|error| {
            self.log.warn(format_args!("{error}"));
            T::default()
        })
    }

    /// The width of the widest label, in DIPs.
    fn widest_label(&self, rows: &[Row]) -> Option<f32> {
        let scale = self.geometry.scale;
        rows.iter()
            .map(|row| Some(self.notifications.text(&row.label, scale)?.width / scale))
            .try_fold(0.0, |widest: f32, width| Some(widest.max(width?)))
    }

    /// The menu just opened, if one did, was opened with the keys: they start on its first row,
    /// and `previous` had the focus before them.
    pub(super) fn menu_from_keys(&mut self, previous: Option<WindowId>) {
        if self.menu.open {
            self.menu.previous = previous;
            self.select(menu::step(&self.menu.rows, None, true), false);
        }
    }

    /// Closes the menu. `refocus` gives the focus back to the window that had it; not when
    /// the user has already turned to another.
    pub(super) fn close_menu(&mut self, window: WindowRef, refocus: bool) {
        if !self.menu.open {
            return;
        }
        self.menu.open = false;
        if self.menu.dragged.take().is_some() {
            window.release_capture();
        }
        self.menu.opening.close();
        if refocus {
            self.refocus(self.menu.previous);
        }
        // The pointer may have left while the menu was open; if not, its next move tells.
        self.inside = false;
        self.pointer = None;
        self.hover.set_target(0.0);
        self.set_hover(window, None);
        self.apply_hit_region(window);
        self.dirty = true;
    }

    /// Gives the focus back to the window that had it.
    pub(super) fn refocus(&self, previous: Option<WindowId>) {
        match previous {
            Some(previous) if apps::is_user_window(previous) => apps::activate(previous),
            // The launchpad keeps the focus it has.
            _ if self.launchpad_open => {}
            _ => apps::focus_desktop(),
        }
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
    pub(super) fn place_menu(&mut self) -> platform::Result<()> {
        let rect = self.menu_rect();
        self.menu.opening.aim(rect);
        let look = self.menu.opening.look(rect.bottom);
        let scene = self.scene.as_ref();
        scene.map_or(Ok(()), |scene| {
            scene.place_menu(&look, rect, self.geometry.scale)
        })
    }

    /// Draws the menu again if a level in it changed since the last frame.
    pub(super) fn refresh_menu(&mut self) {
        if std::mem::take(&mut self.menu.stale) {
            self.draw_menu();
        }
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
        let values: Vec<Option<Text>> = self
            .menu
            .rows
            .iter()
            .map(|row| {
                let value = row.level.as_ref()?.value();
                self.notifications.text(&value, scale)
            })
            .collect();
        let check = self.notifications.glyph(style::CHECK_GLYPH, scale);
        let device = self.menu.rows.iter().filter_map(|row| row.level.as_ref());
        let muted = device
            .filter(|level| level.channel == Channel::Device)
            .any(|level| level.muted);
        let speaker = self
            .notifications
            .sign_glyph(status::mute_glyph(muted), scale);
        let (Some(scene), Some(labels), Some(check), Some(speaker)) =
            (&mut self.scene, labels, check, speaker)
        else {
            return;
        };
        let look = MenuLook {
            size: self.menu.size,
            rows: &self.menu.rows,
            labels: &labels,
            values: &values,
            check: &check,
            speaker: &speaker,
        };
        if let Err(error) = scene.set_menu(&look, scale) {
            self.log.warn(format_args!("{error}"));
        }
        self.show_selected();
    }

    fn show_selected(&mut self) {
        let rect = self.menu.selected.map(|index| {
            let scale = self.geometry.scale;
            let button = menu::button(&self.menu.rows, index, self.menu.size.0);
            if let Some(button) = button.filter(|_| self.menu.on_button) {
                return RectF {
                    left: button.left * scale,
                    top: button.top * scale,
                    right: button.right * scale,
                    bottom: button.bottom * scale,
                };
            }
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

    fn select(&mut self, selected: Option<usize>, on_button: bool) {
        if (self.menu.selected, self.menu.on_button) != (selected, on_button) {
            (self.menu.selected, self.menu.on_button) = (selected, on_button);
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

    /// Whether a client point is on the button of a row.
    fn is_on_button(&self, row: Option<usize>, point: PointPx) -> bool {
        let rect = self.menu_rect();
        let scale = self.geometry.scale;
        let (x, y) = (
            (point.x as f32 - rect.left) / scale,
            (point.y as f32 - rect.top) / scale,
        );
        row.and_then(|index| menu::button(&self.menu.rows, index, self.menu.size.0))
            .is_some_and(|b| x >= b.left && x < b.right && y >= b.top && y < b.bottom)
    }

    /// Handles an event while a menu is open. False when the rest of the dock should see it.
    pub(super) fn menu_event(&mut self, window: WindowRef, event: &Event) -> bool {
        if !self.menu.open {
            return false;
        }
        match *event {
            Event::PointerMove(point) if self.menu.dragged.is_some() => {
                self.drag_level(point);
                true
            }
            Event::PointerMove(point) => {
                let row = self.menu_hit(point).flatten();
                self.select(row, self.is_on_button(row, point));
                true
            }
            Event::PointerLeave => {
                self.menu.pressed = None;
                self.select(None, false);
                true
            }
            Event::ButtonDown(button, point) => {
                if let Some(row) = self.menu_hit(point) {
                    self.menu.pressed = row;
                    self.menu.selected = row;
                    self.menu.on_button = self.is_on_button(row, point);
                    self.show_selected();
                    if button == Button::Left
                        && let Some(index) = row
                        && self.menu.rows[index].level.is_some()
                        && !self.menu.on_button
                    {
                        self.menu.dragged = Some(index);
                        window.capture();
                        self.drag_level(point);
                    }
                    return true;
                }
                // A left click beside the menu only closes it; a right click opens another.
                self.close_menu(window, button == Button::Left);
                button == Button::Left
            }
            Event::ButtonUp(Button::Left, _) if self.menu.dragged.is_some() => {
                self.menu.dragged = None;
                self.menu.pressed = None;
                window.release_capture();
                self.show_selected();
                true
            }
            Event::CaptureLost => {
                self.menu.dragged = None;
                true
            }
            Event::ButtonUp(_, point) => {
                let pressed = self.menu.pressed.take();
                let row = self.menu_hit(point).flatten();
                // Beside a level only the button is pressed, not the row.
                let beside = row.is_some_and(|index| self.menu.rows[index].level.is_some())
                    && !self.is_on_button(row, point);
                if row.is_some() && row == pressed && !beside {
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
                self.select(next, false);
                true
            }
            Event::Key(key @ (VK_LEFT | VK_RIGHT)) => {
                if let Some(index) = self.menu.selected
                    && let Some(level) = &self.menu.rows[index].level
                {
                    let percent = if key == VK_RIGHT {
                        level.percent.saturating_add(LEVEL_STEP).min(100)
                    } else {
                        level.percent.saturating_sub(LEVEL_STEP)
                    };
                    self.set_row_level(index, percent);
                }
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

    /// Sets the dragged level to where the pointer is along its track.
    fn drag_level(&mut self, point: PointPx) {
        let Some(index) = self.menu.dragged else {
            return;
        };
        let x = (point.x as f32 - self.menu_rect().left) / self.geometry.scale;
        let percent = menu::percent_at(&self.menu.rows, index, self.menu.size.0, x);
        self.set_row_level(index, percent);
    }

    fn set_row_level(&mut self, index: usize, percent: u8) {
        let Some(level) = self
            .menu
            .rows
            .get_mut(index)
            .and_then(|row| row.level.as_mut())
        else {
            return;
        };
        let muted = level.muted && percent == 0;
        if (level.percent, level.muted) == (percent, muted) {
            return;
        }
        (level.percent, level.muted) = (percent, muted);
        let channel = level.channel.clone();
        self.menu.stale = true;
        self.dirty = true;
        self.set_level(channel, percent);
    }

    /// Shows the device's volume as it is now, unless the user is setting it right here.
    pub(super) fn show_device_level(&mut self, percent: u8, muted: bool) {
        if !self.menu.open || self.menu.dragged.is_some() {
            return;
        }
        for row in &mut self.menu.rows {
            if let Some(Command::Mute(turn_off)) = &mut row.command {
                *turn_off = !muted;
            }
            if let Some(level) = &mut row.level
                && level.channel == Channel::Device
            {
                *level = Level {
                    channel: Channel::Device,
                    percent,
                    muted,
                };
            }
        }
        self.menu.stale = true;
        self.dirty = true;
    }

    fn choose(&mut self, window: WindowRef, row: Option<usize>) {
        let Some(command) = row
            .and_then(|index| self.menu.rows.get(index))
            .and_then(|row| row.command.clone())
        else {
            return;
        };
        let target = self.menu.previous;
        // The menu stays: its level shows the change, which is as likely to be undone.
        if let Command::Mute(muted) = command {
            self.mute(muted);
            self.show_selected();
            return;
        }
        // Going back to the window before would take the right to bring another one forward, or
        // a question of Windows.
        self.close_menu(
            window,
            !matches!(
                command,
                Command::Show(_)
                    | Command::EmptyBin
                    | Command::Open(_)
                    | Command::OpenElevated(_)
                    | Command::Run(_)
                    | Command::Reveal(_)
            ),
        );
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
            Command::Open(name) => self.launch(window, name),
            Command::OpenElevated(name) => {
                self.submit(Job::Launch {
                    name,
                    elevated: true,
                });
            }
            Command::Run(link) => self.submit(Job::RunAction(link)),
            Command::Reveal(path) => self.submit(Job::Reveal { path }),
            Command::EmptyBin => self.empty_bin(),
            Command::Show(target) => self.bring(target),
            Command::Close(windows) => self.close_windows(&windows),
            Command::Layout(layout) => self.switch_language(window, target, layout),
            Command::PowerMode(mode) => self.set_power_mode(mode),
            Command::KeepAwake(on) => self.keep_awake(on),
            Command::Mute(_) => {}
            Command::Settings(page) => self.open_settings_page(page),
            Command::Update(step) => self.step_update(window, step),
        }
    }
}
