//! The menu of a program: to the folder of tools or out of it, and out of sight or back.

use platform::PointPx;
use platform::compose::{Layer, RectF, Transform};
use platform::window::{Button, Event};

use super::board::{CellId, Kit};
use super::look;
use super::view::{VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP, View};
use crate::dock::draw::{draw_background, rounded};
use crate::dock::style;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    ToTools,
    OutOfTools,
    Hide,
    Unhide,
}

impl Command {
    fn label(self) -> &'static str {
        match self {
            Self::ToTools => "Move to Tools",
            Self::OutOfTools => "Move out of Tools",
            Self::Hide => "Hide",
            Self::Unhide => "Unhide",
        }
    }
}

pub(super) struct Menu {
    /// The program it is for.
    id: String,
    commands: [Command; 2],
    /// The height of a command, and the room above the first.
    row: f32,
    room: f32,
    /// On the screen, in pixels.
    rect: RectF,
    highlight: Layer,
    chosen: Option<usize>,
}

impl Menu {
    fn new(
        kit: &Kit,
        slot: &Layer,
        (id, commands): (String, [Command; 2]),
        at: (f32, f32),
        screen: RectF,
    ) -> platform::Result<Self> {
        let font = kit.font(style::TEXT_SIZE, 400);
        let texts = [
            kit.fonts.layout(commands[0].label(), font)?,
            kit.fonts.layout(commands[1].label(), font)?,
        ];
        let widest = texts[0].width.max(texts[1].width);
        let (room, row) = (kit.px(look::MENU_ROOM), kit.px(look::MENU_ROW));
        let wide = (widest + 2.0 * kit.px(look::MENU_INSET)).ceil();
        let (width, height) = (wide + 2.0 * room, texts.len() as f32 * row + 2.0 * room);
        // Under the pointer, and inside the screen.
        let left = at.0.min(screen.right - width).max(screen.left).round();
        let top = at.1.min(screen.bottom - height).max(screen.top).round();

        let layer = kit.compositor.create_layer()?;
        layer.set_image(Some(&draw_background(
            &kit.compositor,
            width,
            height,
            style::OVERFLOW_RADIUS * kit.scale,
            style::POPUP_FILL,
        )?))?;
        layer.set_transform(Transform::translate(left, top))?;
        let highlight = kit.compositor.create_layer()?;
        highlight.set_image(Some(&rounded(
            &kit.compositor,
            wide,
            row,
            kit.px(look::MENU_ROOM),
            style::HOVER_FILL,
        )?))?;
        highlight.set_transform(Transform::translate(room, room))?;
        highlight.set_opacity(0.0)?;
        layer.add(&highlight)?;
        for (index, text) in texts.iter().enumerate() {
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
                (room + index as f32 * row + (row - text.height) / 2.0).round(),
            ))?;
            layer.add(&name)?;
        }
        slot.add(&layer)?;
        Ok(Self {
            id,
            commands,
            row,
            room,
            rect: RectF {
                left,
                top,
                right: left + width,
                bottom: top + height,
            },
            highlight,
            chosen: None,
        })
    }

    fn holds(&self, point: PointPx) -> bool {
        let (x, y) = (point.x as f32, point.y as f32);
        let rect = self.rect;
        x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
    }

    /// The command under a point; the rim belongs to the nearest one.
    fn command_at(&self, point: PointPx) -> Option<usize> {
        let down = (point.y as f32 - self.rect.top - self.room).max(0.0) / self.row;
        self.holds(point)
            .then(|| (down as usize).min(self.commands.len() - 1))
    }
}

impl View {
    /// Shows the menu of the program at `index` of the board in use; a folder has none.
    pub(super) fn open_menu(&mut self, index: usize, at: (f32, f32), chosen: bool) {
        let Some(CellId::App(id)) = self.board().0.cell(index).map(|cell| cell.id.clone()) else {
            return;
        };
        let Some(order) = &self.library.order else {
            return;
        };
        let commands = [
            if order.is_tool(&id) {
                Command::OutOfTools
            } else {
                Command::ToTools
            },
            if order.is_hidden(&id) {
                Command::Unhide
            } else {
                Command::Hide
            },
        ];
        match Menu::new(&self.kit, &self.lifted, (id, commands), at, self.screen) {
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
            let top = menu.room + chosen.unwrap_or(0) as f32 * menu.row;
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
    pub(super) fn menu_event(&mut self, event: &Event) -> bool {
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
                    self.run_command(index);
                }
                true
            }
            Event::Key(VK_RETURN) => {
                if let Some(index) = menu.chosen {
                    self.run_command(index);
                }
                true
            }
            Event::Key(VK_UP | VK_DOWN) => {
                // Of two, the other one.
                self.choose_command(Some(menu.chosen.map_or(0, |index| 1 - index)));
                true
            }
            Event::Key(VK_ESCAPE) => {
                self.close_menu();
                true
            }
            Event::Key(_) | Event::Text(_) | Event::Wheel(_) => true,
            _ => false,
        }
    }

    fn run_command(&mut self, index: usize) {
        let of = |menu: &Menu| Some((menu.id.clone(), *menu.commands.get(index)?));
        let Some((id, command)) = self.menu.as_ref().and_then(of) else {
            return;
        };
        self.close_menu();
        let Some(order) = &mut self.library.order else {
            return;
        };
        let before = order.clone();
        match command {
            Command::OutOfTools => order.move_from_tools(&id),
            Command::ToTools => order.move_to_tools(&id),
            Command::Hide | Command::Unhide => order.set_hidden(&id, command == Command::Hide),
        }
        // The folder it was in may be gone or elsewhere in the order.
        self.close_folder();
        self.save_if_changed(&before);
        self.refresh(None);
    }
}
