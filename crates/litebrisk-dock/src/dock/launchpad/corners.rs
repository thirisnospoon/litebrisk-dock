//! The round buttons in the bottom right corner: the user's account, Windows' settings and
//! power.

use platform::account::Account;
use platform::compose::{Layer, Paint, RectF, Transform};
use platform::session::{self, End};
use platform::text::Font;
use platform::window::WindowRef;

use super::board::Kit;
use super::look;
use super::menu::{Command, Menu};
use super::view::{View, holds};
use crate::dock::style;

/// Hibernate only where the PC can.
fn power_ends(can_hibernate: bool) -> Vec<End> {
    let mut ends = vec![End::Sleep, End::Restart, End::ShutDown];
    if can_hibernate {
        ends.insert(1, End::Hibernate);
    }
    ends
}

pub(super) fn label(end: End) -> &'static str {
    match end {
        End::Lock => "Lock",
        End::Sleep => "Sleep",
        End::Hibernate => "Hibernate",
        End::SignOut => "Sign out",
        End::Restart => "Restart",
        End::ShutDown => "Shut down",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Corner {
    Account,
    Settings,
    Power,
}

struct Button {
    corner: Corner,
    layer: Layer,
    rect: RectF,
}

impl Button {
    fn new(kit: &Kit, corner: Corner, left: f32, top: f32) -> platform::Result<Self> {
        let edge = kit.px(look::CORNER);
        let layer = kit.compositor.create_layer()?;
        layer.set_transform(Transform::translate(left, top))?;
        layer.set_opacity(look::CORNER_OPACITY)?;
        Ok(Self {
            corner,
            layer,
            rect: RectF {
                left,
                top,
                right: left + edge,
                bottom: top + edge,
            },
        })
    }
}

pub(super) struct Corners {
    pub(super) layer: Layer,
    buttons: [Button; 3],
}

impl Corners {
    pub(super) fn new(kit: &Kit, screen: RectF) -> platform::Result<Self> {
        let (edge, margin) = (kit.px(look::CORNER), kit.px(look::CORNER_MARGIN));
        let top = screen.bottom - margin - edge;
        let power = screen.right - margin - edge;
        let step = edge + kit.px(look::CORNER_GAP);
        let buttons = [
            Button::new(kit, Corner::Account, power - 2.0 * step, top)?,
            Button::new(kit, Corner::Settings, power - step, top)?,
            Button::new(kit, Corner::Power, power, top)?,
        ];
        let layer = kit.compositor.create_layer()?;
        for (button, glyph) in
            buttons
                .iter()
                .zip([look::PERSON_GLYPH, look::SETTINGS_GLYPH, look::POWER_GLYPH])
        {
            draw_glyph(kit, &button.layer, glyph)?;
            layer.add(&button.layer)?;
        }
        Ok(Self { layer, buttons })
    }

    /// Shows the account's picture, or a sign for it.
    fn set_account(&self, kit: &Kit, account: &Account) -> platform::Result<()> {
        let [button, ..] = &self.buttons;
        match &account.picture {
            Some(picture) => {
                let image =
                    kit.compositor
                        .image_from_pixels(picture, picture.width, picture.height)?;
                button.layer.set_image(Some(&image))
            }
            None => draw_glyph(kit, &button.layer, look::PERSON_GLYPH),
        }
    }

    pub(super) fn at(&self, x: f32, y: f32) -> Option<Corner> {
        self.buttons
            .iter()
            .find(|button| holds(button.rect, x, y))
            .map(|button| button.corner)
    }

    /// The one under the pointer is bright.
    pub(super) fn show(&self, hovered: Option<Corner>) -> platform::Result<()> {
        self.buttons.iter().try_for_each(|button| {
            button.layer.set_opacity(if hovered == Some(button.corner) {
                1.0
            } else {
                look::CORNER_OPACITY
            })
        })
    }

    fn rect(&self, corner: Corner) -> RectF {
        self.buttons[corner as usize].rect
    }
}

fn draw_glyph(kit: &Kit, layer: &Layer, glyph: &str) -> platform::Result<()> {
    let edge = kit.px(look::CORNER);
    let font = Font {
        family: style::ICON_FONT,
        size: look::CORNER_GLYPH_SIZE * kit.scale,
        weight: 400,
    };
    let glyph = kit.fonts.layout(glyph, font)?;
    let mut drawn = Ok(());
    let image = kit
        .compositor
        .create_image(edge as u32, edge as u32, |canvas| {
            let plate = RectF {
                left: 0.0,
                top: 0.0,
                right: edge,
                bottom: edge,
            };
            drawn = canvas
                .fill_round_rect(plate, edge / 2.0, Paint::Solid(look::FIELD_FILL))
                .and_then(|()| {
                    canvas.draw_text(
                        &glyph,
                        ((edge - glyph.width) / 2.0).round(),
                        ((edge - glyph.height) / 2.0).round(),
                        style::TEXT_COLOR,
                    )
                });
        })?;
    drawn?;
    layer.set_image(Some(&image))
}

impl View {
    pub(super) fn show_account(&mut self) {
        if let Some(account) = &self.library.account {
            let shown = self.corners.set_account(&self.kit, account);
            self.check(shown);
            self.dirty = true;
        }
    }

    pub(super) fn open_corner(&mut self, window: WindowRef, corner: Corner) {
        match corner {
            Corner::Settings => self.open_page(window, "ms-settings:"),
            Corner::Account | Corner::Power => self.open_corner_menu(corner, false),
        }
    }

    /// `chosen` marks the first command, for the arrow keys.
    pub(super) fn open_corner_menu(&mut self, corner: Corner, chosen: bool) {
        let commands = match corner {
            Corner::Account => vec![
                Command::Account,
                Command::End(End::Lock),
                Command::End(End::SignOut),
            ],
            Corner::Settings => return,
            Corner::Power => power_ends(session::can_hibernate())
                .into_iter()
                .map(Command::End)
                .collect(),
        };
        let rect = self.corners.rect(corner);
        let at = (rect.left, rect.top - self.kit.px(look::MENU_ROOM));
        let account = self.library.account.as_ref();
        let title = account
            .filter(|_| corner == Corner::Account)
            .map(|account| account.name.clone());
        self.show_menu(title.as_deref(), commands, at, Menu::ABOVE, chosen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hibernate_is_there_only_where_the_pc_can() {
        assert!(!power_ends(false).contains(&End::Hibernate));
        assert_eq!(power_ends(true)[..2], [End::Sleep, End::Hibernate]);
    }
}
