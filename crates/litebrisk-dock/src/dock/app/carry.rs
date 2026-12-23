//! Carrying an icon of the row to another place or off the dock. The window hears the pointer
//! wherever it goes, and reaches up the screen for as long as the icon is in the air.

use domain::magnify::Metrics;
use domain::row;
use domain::spring::Spring;
use platform::PointPx;
use platform::appbar::AppBarNotice;
use platform::window::{Button, Event, WindowRef};

use super::{Dock, Kind};
use crate::dock::style;

const VK_ESCAPE: u16 = 0x1B;

/// An icon in the air: the client x of its centre, how far that is above the window's bottom
/// edge, and its size, in pixels. The window grows and shrinks at its top while the icon is
/// up there.
#[derive(Debug, Clone, Copy)]
struct Spot {
    x: f32,
    above: f32,
    size: f32,
}

/// What letting a carried icon go does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drop {
    /// Puts it at this place in the row.
    At(usize),
    /// Unpins it; a running app goes to this place, one that does not run leaves the dock.
    Unpin(Option<usize>),
}

impl Drop {
    fn place(self) -> Option<usize> {
        match self {
            Self::At(at) => Some(at),
            Self::Unpin(at) => at,
        }
    }
}

/// The label above a carried icon that says letting it go removes it.
pub(super) struct Badge {
    opening: Spring,
    /// In pixels, once drawn.
    size: (f32, f32),
}

impl Default for Badge {
    fn default() -> Self {
        Self {
            opening: Spring::new(0.0, style::OVERFLOW_SETTLE),
            size: (0.0, 0.0),
        }
    }
}

/// The icon under the pointer.
pub(super) struct Carry {
    /// Its item, which stays in the list until the icon is put down.
    from: usize,
    /// Where it would go now.
    drop: Drop,
    /// The pointer: its client x and how far it is above the window's bottom edge.
    pointer: (f32, f32),
    /// The same height when the button went down.
    start: f32,
    /// From the pointer to the icon's centre, in icon sizes, so the icon is held by the spot
    /// it was taken by.
    grab: (f32, f32),
    /// In DIPs.
    size: Spring,
}

impl Carry {
    fn spot(&self, scale: f32) -> Spot {
        let size = self.size.value() * scale;
        Spot {
            x: self.pointer.0 + self.grab.0 * size,
            above: self.pointer.1 + self.grab.1 * size,
            size,
        }
    }
}

/// An icon let go: on its way to its place, or going away where it is.
pub(super) struct Flight {
    /// The item whose icon it is.
    name: String,
    from: Spot,
    to: Option<usize>,
    progress: Spring,
}

/// Whether a pointer `above` the bottom edge has taken an icon off the dock: an icon's length
/// clear of the background and of where it was taken, which can be higher up on a magnified
/// icon.
fn is_off(metrics: &Metrics, scale: f32, background: f32, start: f32, above: f32) -> bool {
    above > background.max(start) + metrics.icon * scale
}

impl Dock {
    /// Handles an event while an icon is held, and starts carrying one. False when the rest of
    /// the dock should see the event.
    pub(super) fn carry_event(&mut self, window: WindowRef, event: &Event) -> bool {
        if self.carry.is_none() {
            return match *event {
                Event::PointerMove(point) => self.lift(window, point),
                // The button may go up unheard now; the next move must not lift the icon.
                Event::CaptureLost => {
                    self.pressed = None;
                    self.dirty = true;
                    false
                }
                _ => false,
            };
        }
        match *event {
            Event::PointerMove(point) => {
                self.carry_to(point);
                true
            }
            Event::PointerLeave => {
                self.inside = false;
                true
            }
            Event::ButtonUp(Button::Left, _) => {
                self.put_down(window);
                true
            }
            Event::ButtonDown(..) => true,
            Event::ButtonUp(Button::Right, _) | Event::Key(VK_ESCAPE) | Event::CaptureLost => {
                self.put_back(window);
                true
            }
            Event::DpiChanged
            | Event::DisplayChanged
            | Event::AppBar(AppBarNotice::FullScreen(true)) => {
                self.put_back(window);
                false
            }
            _ => false,
        }
    }

    /// Lifts the pressed icon once the pointer has moved far enough.
    fn lift(&mut self, window: WindowRef, point: PointPx) -> bool {
        let Some((index, start)) = self.pressed else {
            return false;
        };
        let scale = self.geometry.scale;
        let moved = ((point.x - start.x) as f32).hypot((point.y - start.y) as f32);
        if moved < style::DRAG_THRESHOLD * scale || !self.can_carry(index) {
            return false;
        }
        let Some(&slot) = self.layout.slots.get(index) else {
            return false;
        };
        self.close_previews(window);
        self.pressed = None;
        self.flight = None;
        let size = slot.size * scale;
        let height = self.geometry.window.height() as f32;
        let mut shrink = Spring::new(slot.size, style::HOVER_SETTLE);
        shrink.set_target(self.geometry.metrics.icon * style::DRAG_SCALE);
        self.carry = Some(Carry {
            from: index,
            drop: Drop::At(index),
            pointer: (point.x as f32, height - point.y as f32),
            start: height - start.y as f32,
            grab: (
                (self.geometry.to_client(slot.center) - start.x as f32) / size,
                (start.y as f32 - (self.geometry.baseline - size / 2.0)) / size,
            ),
            size: shrink,
        });
        self.row.lift(index);
        // The row rests while an icon is carried, so its places stay where they are.
        self.pointer = None;
        self.hover.set_target(0.0);
        self.set_hover(window, None);
        self.show_carried();
        self.relayout(window);
        self.carry_to(point);
        true
    }

    /// Every item but the launchpad's and the recycle bin can be carried.
    pub(super) fn can_carry(&self, index: usize) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| matches!(item.kind, Kind::Pin(_) | Kind::Running))
    }

    /// Follows the pointer, and opens the place the icon would go to.
    fn carry_to(&mut self, point: PointPx) {
        let pointer = (
            point.x as f32,
            self.geometry.window.height() as f32 - point.y as f32,
        );
        let Some(carry) = &mut self.carry else {
            return;
        };
        carry.pointer = pointer;
        let (from, start) = (carry.from, carry.start);
        let drop = self.drop_at(from, start, pointer.1, self.geometry.to_dock(point.x));
        self.row.aim(drop.place());
        let removes = matches!(drop, Drop::Unpin(_));
        self.badge
            .opening
            .set_target(if removes { 1.0 } else { 0.0 });
        if let Some(carry) = &mut self.carry {
            carry.drop = drop;
        }
        self.dirty = true;
    }

    /// What letting go of the item at `from` does at `x` along the dock.
    fn drop_at(&self, from: usize, start: f32, above: f32, x: f32) -> Drop {
        let geometry = &self.geometry;
        let background = geometry.window.height() as f32 - geometry.background_top;
        if is_off(&geometry.metrics, geometry.scale, background, start, above) {
            return match self.items.get(from) {
                // Still running, it follows the other programs.
                Some(item) if matches!(item.kind, Kind::Pin(_)) => {
                    Drop::Unpin(item.running().then_some(self.programs_end(self.row.len())))
                }
                // A running app cannot be taken off; it stays where it was.
                _ => Drop::At(from),
            };
        }
        // The launchpad keeps the first place, and the recycle bin the last.
        Drop::At(row::place_at(&geometry.metrics, self.items.len(), x).max(1))
    }

    /// Puts the icon down where it is held, and saves the pins when they changed.
    fn put_down(&mut self, window: WindowRef) {
        let Some(carry) = self.carry.take() else {
            return;
        };
        let mut item = self.items.remove(carry.from);
        let name = item.name.clone();
        if matches!(carry.drop, Drop::Unpin(_)) {
            item.kind = Kind::Running;
        }
        let to = carry.drop.place();
        if let Some(to) = to {
            self.items.insert(to, item);
        }
        self.save_pins();
        self.let_go(window, &carry, name, to);
    }

    /// Puts the icon back where it was taken from.
    pub(super) fn put_back(&mut self, window: WindowRef) {
        if let Some(carry) = self.carry.take()
            && let Some(name) = self.items.get(carry.from).map(|item| item.name.clone())
        {
            let from = carry.from;
            self.let_go(window, &carry, name, Some(from));
        }
    }

    /// Sends the icon to the item at `to`, or away, and shows what changed meanwhile.
    fn let_go(&mut self, window: WindowRef, carry: &Carry, name: String, to: Option<usize>) {
        window.release_capture();
        if let Some(to) = to {
            self.row.land(to);
        }
        let mut progress = Spring::new(0.0, style::ROW_SETTLE);
        progress.set_target(1.0);
        let count = self.items.len();
        self.rearrange(window);
        self.flight = Some(Flight {
            name,
            from: carry.spot(self.geometry.scale),
            // Apps that came or went while the icon was held may have moved its place.
            to: to.filter(|_| self.items.len() == count),
            progress,
        });
        self.badge.opening.set_target(0.0);
        self.show_carried();
        self.relayout(window);
        self.dirty = true;
    }

    /// The item whose icon is in the air, and has no place in the row.
    pub(super) fn carried(&self) -> Option<usize> {
        self.carry.as_ref().map(|carry| carry.from)
    }

    /// The item whose icon is on its way to its place in the row.
    pub(super) fn landing(&self) -> Option<usize> {
        self.flight.as_ref().and_then(|flight| flight.to)
    }

    pub(super) fn is_carrying(&self) -> bool {
        self.carry.is_some() || self.flight.is_some()
    }

    /// The room an icon in the air needs above the dock's background, in DIPs: all there is,
    /// which `Geometry` keeps just short of the top of the screen.
    pub(super) fn carry_room(&self, height: i32, scale: f32) -> f32 {
        if self.is_carrying() {
            height as f32 / scale
        } else {
            0.0
        }
    }

    pub(super) fn carry_settled(&self) -> bool {
        self.row.is_settled()
            && self.flight.is_none()
            && self.badge.opening.is_settled()
            && self
                .carry
                .as_ref()
                .is_none_or(|carry| carry.size.is_settled())
    }

    /// Moves the row and the icon in the air on by `dt`.
    pub(super) fn step_carry(&mut self, window: WindowRef, dt: std::time::Duration) {
        self.row.step(dt);
        self.badge.opening.step(dt);
        if let Some(carry) = &mut self.carry {
            carry.size.step(dt);
        }
        if let Some(flight) = &mut self.flight {
            flight.progress.step(dt);
            if flight.progress.is_settled() {
                self.end_flight(window);
            }
        }
    }

    /// The icon is where it was going: its item shows it again.
    pub(super) fn end_flight(&mut self, window: WindowRef) {
        if self.flight.take().is_some() {
            self.hide_ghost();
            self.badge.opening = Badge::default().opening;
            self.place_badge(Spot {
                x: 0.0,
                above: 0.0,
                size: 0.0,
            });
            self.relayout(window);
        }
    }

    /// Shows the icon in the air, with its label, in a scene that does not have them yet.
    pub(super) fn show_carried(&mut self) {
        if !self.is_carrying() {
            return;
        }
        let scale = self.geometry.scale;
        let glyph = self.notifications.glyph(style::REMOVE_GLYPH, scale);
        let label = self.notifications.text(style::REMOVE_LABEL, scale);
        if let (Some(glyph), Some(label), Some(scene)) = (glyph, label, &mut self.scene) {
            match scene.set_badge(&glyph, &label, scale) {
                Ok(size) => self.badge.size = size,
                Err(error) => self.log.warn(format_args!("{error}")),
            }
        }
        let name = match (&self.carry, &self.flight) {
            (Some(carry), _) => self.items.get(carry.from).map(|item| &item.name),
            (None, flight) => flight.as_ref().map(|flight| &flight.name),
        };
        let pixels = name
            .and_then(|name| self.icons.get(name))
            .and_then(Option::as_ref);
        if let Some(pixels) = pixels
            && let Some(scene) = &mut self.scene
            && let Err(error) = scene.set_ghost(Some(pixels), pixels.width as f32)
        {
            self.log.warn(format_args!("{error}"));
        }
    }

    /// Places the icon in the air for this frame.
    pub(super) fn place_carried(&self) -> platform::Result<()> {
        let geometry = &self.geometry;
        let (spot, opacity) = match (&self.carry, &self.flight) {
            (Some(carry), _) => (carry.spot(geometry.scale), 1.0),
            (None, Some(flight)) => {
                let (from, progress) = (flight.from, flight.progress.value());
                let slot = flight.to.and_then(|to| self.layout.slots.get(to));
                match slot {
                    Some(slot) => {
                        let size = slot.size * geometry.scale;
                        let height = geometry.window.height() as f32;
                        let mix = |a: f32, b: f32| a + (b - a) * progress;
                        let spot = Spot {
                            x: mix(from.x, geometry.to_client(slot.center)),
                            above: mix(from.above, height - geometry.baseline + size / 2.0),
                            size: mix(from.size, size),
                        };
                        (spot, 1.0)
                    }
                    None => {
                        let size = from.size * (1.0 - style::LEAVE_SHRINK * progress);
                        (Spot { size, ..from }, 1.0 - progress)
                    }
                }
            }
            (None, None) => return Ok(()),
        };
        let Some(scene) = &self.scene else {
            return Ok(());
        };
        let y = geometry.window.height() as f32 - spot.above;
        self.place_badge(spot);
        scene.place_ghost(spot.x, y, spot.size, opacity)
    }

    /// Places the label above an icon in the air, or under one near the top of the screen.
    fn place_badge(&self, spot: Spot) {
        let Some(scene) = &self.scene else {
            return;
        };
        let gap = (style::OVERFLOW_GAP * self.geometry.scale).round();
        let (width, height) = self.badge.size;
        let icon_top = self.geometry.window.height() as f32 - spot.above - spot.size / 2.0;
        let above = icon_top - gap - height;
        let top = if above >= 0.0 {
            above
        } else {
            icon_top + spot.size + gap
        };
        let last = (self.geometry.window.width() as f32 - gap - width).max(gap);
        let left = (spot.x - width / 2.0).clamp(gap, last);
        let open = self.badge.opening.value();
        if let Err(error) = scene.place_badge(left, top, open, self.geometry.scale) {
            self.log.warn(format_args!("{error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_is_off_the_dock_only_well_above_it() {
        let metrics = Metrics {
            icon: 40.0,
            gap: 5.0,
            padding: 7.0,
            max_scale: 3.0,
            reach: 2.6,
            apart: 0.0,
        };
        // Taken low on the icon: an icon's length above the background, at 125%.
        assert!(!is_off(&metrics, 1.25, 70.0, 30.0, 119.0));
        assert!(is_off(&metrics, 1.25, 70.0, 30.0, 121.0));
        // Taken near the top of a magnified icon, already above the background.
        assert!(!is_off(&metrics, 1.25, 70.0, 160.0, 200.0));
        assert!(is_off(&metrics, 1.25, 70.0, 160.0, 211.0));
    }
}
