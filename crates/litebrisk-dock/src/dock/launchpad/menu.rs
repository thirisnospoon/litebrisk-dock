//! The menu of a program: one command, to the folder of tools or back.

use platform::PointPx;
use platform::compose::{Layer, RectF, Transform};
use platform::window::{Button, Event};

use super::board::{CellId, Kit};
use super::look;
use super::view::{VK_ESCAPE, VK_RETURN, View};
use crate::dock::draw::{draw_background, rounded};
use crate::dock::style;

pub(super) struct Menu {
    /// The program it is for.
    id: String,
    /// The program is a tool, and the command takes it back.
    back: bool,
    /// On the screen, in pixels.
    rect: RectF,
    highlight: Layer,
    chosen: bool,
}

impl Menu {
    fn new(
        kit: &Kit,
        slot: &Layer,
        (id, back): (String, bool),
        at: (f32, f32),
        screen: RectF,
    ) -> platform::Result<Self> {
        let label = if back {
            "Move out of Tools"
        } else {
            "Move to Tools"
        };
        let text = kit.fonts.layout(label, kit.font(style::TEXT_SIZE, 400))?;
        let (room, row) = (kit.px(look::MENU_ROOM), kit.px(look::MENU_ROW));
        let wide = (text.width + 2.0 * kit.px(look::MENU_INSET)).ceil();
        let (width, height) = (wide + 2.0 * room, row + 2.0 * room);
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
        let name = kit.compositor.create_layer()?;
        let mut drawn = Ok(());
        name.set_image(Some(&kit.compositor.create_image(
            text.width.ceil() as u32 + 2,
            text.height.ceil() as u32,
            |canvas| drawn = canvas.draw_text(&text, 1.0, 0.0, style::TEXT_COLOR),
        )?))?;
        drawn?;
        name.set_transform(Transform::translate(
            room + kit.px(look::MENU_INSET) - 1.0,
            ((height - text.height) / 2.0).round(),
        ))?;
        layer.add(&highlight)?;
        layer.add(&name)?;
        slot.add(&layer)?;
        Ok(Self {
            id,
            back,
            rect: RectF {
                left,
                top,
                right: left + width,
                bottom: top + height,
            },
            highlight,
            chosen: false,
        })
    }

    fn holds(&self, point: PointPx) -> bool {
        let (x, y) = (point.x as f32, point.y as f32);
        let rect = self.rect;
        x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
    }
}

impl View {
    /// Shows the menu of the program at `index` of the board in use; a folder has none.
    pub(super) fn open_menu(&mut self, index: usize, at: (f32, f32), chosen: bool) {
        let Some(CellId::App(id)) = self.board().0.cell(index).map(|cell| cell.id.clone()) else {
            return;
        };
        let Some(back) = self.library.order.as_ref().map(|order| order.is_tool(&id)) else {
            return;
        };
        match Menu::new(&self.kit, &self.lifted, (id, back), at, self.screen) {
            Ok(menu) => {
                self.menu = Some(menu);
                self.choose_command(chosen);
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

    fn choose_command(&mut self, chosen: bool) {
        if let Some(menu) = &mut self.menu
            && menu.chosen != chosen
        {
            menu.chosen = chosen;
            let shown = menu.highlight.set_opacity(if chosen { 1.0 } else { 0.0 });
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
                let over = menu.holds(point);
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
                if menu.holds(point) {
                    self.run_command();
                }
                true
            }
            Event::Key(VK_RETURN) if menu.chosen => {
                self.run_command();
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

    fn run_command(&mut self) {
        let Some((id, back)) = self.menu.as_ref().map(|menu| (menu.id.clone(), menu.back)) else {
            return;
        };
        self.close_menu();
        let Some(order) = &mut self.library.order else {
            return;
        };
        let before = order.clone();
        if back {
            order.move_from_tools(&id);
        } else {
            order.move_to_tools(&id);
        }
        // The folder it was in may be gone or elsewhere in the order.
        self.close_folder();
        self.save_if_changed(&before);
        self.refresh(None);
    }
}
