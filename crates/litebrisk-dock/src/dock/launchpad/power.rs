//! The button in the corner that locks, ends the session or turns the PC off.

use platform::compose::{Layer, Paint, RectF, Transform};
use platform::session::End;
use platform::text::Font;

use super::board::Kit;
use super::look;
use super::menu::{Command, Menu};
use super::view::View;
use crate::dock::style;

const COMMANDS: [End; 5] = [
    End::Lock,
    End::Sleep,
    End::SignOut,
    End::Restart,
    End::ShutDown,
];

pub(super) fn label(end: End) -> &'static str {
    match end {
        End::Lock => "Lock",
        End::Sleep => "Sleep",
        End::SignOut => "Sign out",
        End::Restart => "Restart",
        End::ShutDown => "Shut down",
    }
}

pub(super) struct PowerButton {
    pub(super) layer: Layer,
    pub(super) rect: RectF,
}

impl PowerButton {
    pub(super) fn new(kit: &Kit, screen: RectF) -> platform::Result<Self> {
        let (edge, margin) = (kit.px(look::POWER), kit.px(look::POWER_MARGIN));
        let rect = RectF {
            left: screen.right - margin - edge,
            top: screen.bottom - margin - edge,
            right: screen.right - margin,
            bottom: screen.bottom - margin,
        };
        let font = Font {
            family: style::ICON_FONT,
            size: look::POWER_GLYPH_SIZE * kit.scale,
            weight: 400,
        };
        let glyph = kit.fonts.layout(look::POWER_GLYPH, font)?;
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
        let layer = kit.compositor.create_layer()?;
        layer.set_image(Some(&image))?;
        layer.set_transform(Transform::translate(rect.left, rect.top))?;
        layer.set_opacity(look::POWER_OPACITY)?;
        Ok(Self { layer, rect })
    }

    /// Bright under the pointer.
    pub(super) fn show(&self, hovered: bool) -> platform::Result<()> {
        self.layer
            .set_opacity(if hovered { 1.0 } else { look::POWER_OPACITY })
    }
}

impl View {
    /// `chosen` marks the first command, for the arrow keys.
    pub(super) fn open_power_menu(&mut self, chosen: bool) {
        let commands = COMMANDS.map(Command::End).to_vec();
        let at = (
            self.power.rect.right,
            self.power.rect.top - self.kit.px(look::MENU_ROOM),
        );
        self.show_menu(commands, at, Menu::ABOVE, chosen);
    }
}
