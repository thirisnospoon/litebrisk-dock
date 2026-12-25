//! The launchpad's menus: of a program, to the folder of tools or out of it and out of sight or
//! back; of a file; and of the
//! buttons in the corners.

use std::time::Duration;

use domain::launchpad::Order;
use domain::spring::Spring;
use platform::PointPx;
use platform::compose::{Layer, RectF, Transform};
use platform::session::End;
use platform::window::{Button, Event, WindowRef};

use super::Request;
use super::board::{CellId, Kit};
use super::corners::{self, Corner};
use super::look;
use super::view::{VK_DOWN, VK_ESCAPE, VK_RETURN, VK_TAB, VK_UP, View};
use crate::dock::draw::{draw_background, rounded};
use crate::dock::{style, unfold};

/// What a row does, and to which program or file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Command {
    ToTools(String),
    OutOfTools(String),
    Hide(String),
    Unhide(String),
    Reveal(String),
    /// Opens the account in Windows' settings.
    Account,
    End(End),
}

impl Command {
    fn label(&self) -> &'static str {
        match self {
            Self::ToTools(_) => "Move to Tools",
            Self::OutOfTools(_) => "Move out of Tools",
            Self::Hide(_) => "Hide",
            Self::Unhide(_) => "Unhide",
            Self::Reveal(_) => "Show in folder",
            Self::Account => "Account settings",
            Self::End(end) => corners::label(*end),
        }
    }
}

pub(super) struct Menu {
    commands: Vec<Command>,
    /// The height of a command, where the first one begins, and the room beside them.
    row: f32,
    first: f32,
    room: f32,
    /// On the screen, in pixels.
    rect: RectF,
    layer: Layer,
    highlight: Layer,
    chosen: Option<usize>,
    /// It is above the point it opened at.
    above: bool,
    opening: Spring,
}

impl Menu {
    /// Whether a menu grows up or down from the point it opens at.
    pub(super) const ABOVE: bool = true;
    pub(super) const BELOW: bool = false;

    fn new(
        kit: &Kit,
        slot: &Layer,
        title: Option<&str>,
        commands: Vec<Command>,
        (at, above): ((f32, f32), bool),
        screen: RectF,
    ) -> platform::Result<Self> {
        let font = kit.font(style::TEXT_SIZE, 400);
        let texts = commands
            .iter()
            .map(|command| kit.fonts.layout(command.label(), font))
            .collect::<platform::Result<Vec<_>>>()?;
        let title = title
            .map(|title| {
                let font = kit.font(style::TEXT_SIZE, 600);
                kit.fonts
                    .layout_within(title, font, kit.px(look::MENU_TITLE))
            })
            .transpose()?;
        let widest = texts
            .iter()
            .chain(&title)
            .map(|text| text.width)
            .fold(0.0, f32::max);
        let (room, row) = (kit.px(look::MENU_ROOM), kit.px(look::MENU_ROW));
        let first = if title.is_some() { room + row } else { room };
        let wide = (widest + 2.0 * kit.px(look::MENU_INSET)).ceil();
        let (width, height) = (wide + 2.0 * room, first + texts.len() as f32 * row + room);
        // Under the pointer, and inside the screen.
        let left = at.0.min(screen.right - width).max(screen.left).round();
        let top = if above { at.1 - height } else { at.1 };
        let top = top.min(screen.bottom - height).max(screen.top).round();

        let layer = kit.compositor.create_layer()?;
        layer.set_image(Some(&draw_background(
            &kit.compositor,
            width,
            height,
            style::OVERFLOW_RADIUS * kit.scale,
            style::POPUP_FILL,
        )?))?;
        let highlight = kit.compositor.create_layer()?;
        highlight.set_image(Some(&rounded(
            &kit.compositor,
            wide,
            row,
            kit.px(look::MENU_ROOM),
            style::HOVER_FILL,
        )?))?;
        highlight.set_transform(Transform::translate(room, first))?;
        highlight.set_opacity(0.0)?;
        layer.add(&highlight)?;
        // The title stands where a command above the first one would.
        let named = title.iter().map(|title| (first - row, title));
        let rows = texts
            .iter()
            .enumerate()
            .map(|(index, text)| (first + index as f32 * row, text));
        for (top, text) in named.chain(rows) {
            let name = kit.compositor.create_layer()?;
            let mut drawn = Ok(());
            name.set_image(Some(&kit.compositor.create_image(
                text.width.ceil() as u32 + 2,
                text.height.ceil() as u32,
                |canvas| drawn = canvas.draw_text(text, 1.0, 0.0, style::TEXT_COLOR),
            )?))?;
            drawn?;
            name.set_transform(Transform::translate(
                room + kit.px(look::MENU_INSET) - 1.0,
                (top + (row - text.height) / 2.0).round(),
            ))?;
            layer.add(&name)?;
        }
        slot.add(&layer)?;
        let mut menu = Self {
            commands,
            row,
            first,
            room,
            rect: RectF {
                left,
                top,
                right: left + width,
                bottom: top + height,
            },
            layer,
            highlight,
            chosen: None,
            above,
            opening: Spring::new(0.0, style::OPEN_SETTLE),
        };
        menu.opening.set_target(1.0);
        menu.show(kit.scale)?;
        Ok(menu)
    }

    pub(super) fn is_settled(&self) -> bool {
        self.opening.is_settled()
    }

    /// Makes its part of a frame.
    pub(super) fn step(&mut self, dt: Duration, scale: f32) -> platform::Result<()> {
        if self.is_settled() {
            return Ok(());
        }
        self.opening.step(dt);
        self.show(scale)
    }

    /// It grows from the edge it was opened at.
    fn show(&self, scale: f32) -> platform::Result<()> {
        let open = self.opening.value().clamp(0.0, 1.0);
        let mut at = unfold::transform(self.rect, open, scale);
        if !self.above {
            // The same, upside down.
            at.y = self.rect.top + self.rect.bottom
                - at.y
                - at.scale_y * (self.rect.bottom - self.rect.top);
        }
        self.layer.set_transform(at)?;
        self.layer.set_opacity(unfold::opacity(open))
    }

    fn holds(&self, point: PointPx) -> bool {
        let (x, y) = (point.x as f32, point.y as f32);
        let rect = self.rect;
        x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
    }

    /// The command under a point; the rim belongs to the nearest one, and a title to none.
    fn command_at(&self, point: PointPx) -> Option<usize> {
        let below = point.y as f32 - self.rect.top - self.first;
        let down = below.max(0.0) / self.row;
        (self.holds(point) && below >= -self.room)
            .then(|| (down as usize).min(self.commands.len() - 1))
    }
}

impl View {
    /// Shows the menu of the program or file at `index` of the board in use; others have none.
    pub(super) fn open_menu(&mut self, index: usize, at: (f32, f32), chosen: bool) {
        let commands = match self.board().0.cell(index).map(|cell| cell.id.clone()) {
            Some(CellId::App(id)) => {
                let Some(order) = &self.library.order else {
                    return;
                };
                vec![
                    if order.is_tool(&id) {
                        Command::OutOfTools(id.clone())
                    } else {
                        Command::ToTools(id.clone())
                    },
                    if order.is_hidden(&id) {
                        Command::Unhide(id)
                    } else {
                        Command::Hide(id)
                    },
                ]
            }
            Some(CellId::File(path)) => vec![Command::Reveal(path)],
            _ => return,
        };
        self.show_menu(None, commands, at, Menu::BELOW, chosen);
    }

    pub(super) fn show_menu(
        &mut self,
        title: Option<&str>,
        commands: Vec<Command>,
        at: (f32, f32),
        above: bool,
        chosen: bool,
    ) {
        match Menu::new(
            &self.kit,
            &self.lifted,
            title,
            commands,
            (at, above),
            self.screen,
        ) {
            Ok(menu) => {
                self.menu = Some(menu);
                self.choose_command(chosen.then_some(0));
            }
            Err(error) => self.check(Err(error)),
        }
        self.dirty = true;
    }

    pub(super) fn close_menu(&mut self) {
        if self.menu.take().is_some() {
            let cleared = self.lifted.clear();
            self.check(cleared);
            self.dirty = true;
        }
    }

    fn choose_command(&mut self, chosen: Option<usize>) {
        if let Some(menu) = &mut self.menu
            && menu.chosen != chosen
        {
            menu.chosen = chosen;
            let top = menu.first + chosen.unwrap_or(0) as f32 * menu.row;
            let shown = menu
                .highlight
                .set_transform(Transform::translate(menu.room, top))
                .and_then(|()| {
                    menu.highlight
                        .set_opacity(if chosen.is_some() { 1.0 } else { 0.0 })
                });
            self.check(shown);
            self.dirty = true;
        }
    }

    /// Handles an event while the menu is open. False when the rest should see it.
    pub(super) fn menu_event(&mut self, window: WindowRef, event: &Event) -> bool {
        let Some(menu) = &self.menu else {
            return false;
        };
        match *event {
            Event::PointerMove(point) => {
                let over = menu.command_at(point);
                self.choose_command(over);
                true
            }
            // Beside the menu a left click only closes it; a right click opens another.
            Event::ButtonDown(button, point) if !menu.holds(point) => {
                self.close_menu();
                button == Button::Left
            }
            Event::ButtonDown(..) => true,
            Event::ButtonUp(_, point) => {
                if let Some(index) = menu.command_at(point) {
                    self.run_command(window, index);
                }
                true
            }
            Event::Key(VK_RETURN) => {
                if let Some(index) = menu.chosen {
                    self.run_command(window, index);
                }
                true
            }
            Event::Key(key @ (VK_UP | VK_DOWN)) => {
                let count = menu.commands.len();
                let next = match (menu.chosen, key) {
                    (Some(at), VK_DOWN) => (at + 1) % count,
                    (Some(at), _) => (at + count - 1) % count,
                    (None, VK_DOWN) => 0,
                    (None, _) => count - 1,
                };
                self.choose_command(Some(next));
                true
            }
            Event::Key(VK_ESCAPE) => {
                self.close_menu();
                true
            }
            Event::Key(VK_TAB) => {
                let next = match menu.commands.first() {
                    Some(Command::Account) => Corner::Power,
                    Some(Command::End(_)) => Corner::Account,
                    _ => return true,
                };
                self.close_menu();
                self.open_corner_menu(next, true);
                true
            }
            Event::Key(_) | Event::Text(_) | Event::Wheel(_) => true,
            _ => false,
        }
    }

    fn run_command(&mut self, window: WindowRef, index: usize) {
        let of = |menu: &Menu| menu.commands.get(index).cloned();
        let Some(command) = self.menu.as_ref().and_then(of) else {
            return;
        };
        self.close_menu();
        match command {
            Command::End(end) => self.leave(window, Request::End(end)),
            Command::Account => self.open_page(window, "ms-settings:yourinfo"),
            Command::Reveal(path) => self.leave(window, Request::Reveal(path)),
            Command::OutOfTools(id) => self.reorder(|order| order.move_from_tools(&id)),
            Command::ToTools(id) => self.reorder(|order| order.move_to_tools(&id)),
            Command::Hide(id) => self.reorder(|order| order.set_hidden(&id, true)),
            Command::Unhide(id) => self.reorder(|order| order.set_hidden(&id, false)),
        }
    }

    fn reorder(&mut self, change: impl FnOnce(&mut Order)) {
        let Some(order) = &mut self.library.order else {
            return;
        };
        let before = order.clone();
        change(order);
        // The folder it was in may be gone or elsewhere in the order.
        self.close_folder();
        self.save_if_changed(&before);
        self.refresh(None);
    }
}
