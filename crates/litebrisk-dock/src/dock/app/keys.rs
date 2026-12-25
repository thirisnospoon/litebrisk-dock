//! The dock from the keyboard (ADR 0016): Win+1 to 9, and moving over it with the arrows after
//! Win+T. What the keys are at looks as if the pointer were on it.

use domain::magnify::Layout;
use domain::shortcuts::Shortcut;
use platform::PointPx;
use platform::apps::{self, WindowId};
use platform::window::{Button, Event, WindowRef, pointer};

use super::area::Hit;
use super::{Dock, Kind};
use crate::dock::panel::Part;

const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
/// The key next to the right Ctrl that opens menus.
const VK_APPS: u16 = 0x5D;

/// What the keys are at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// An item of the row.
    Item(usize),
    /// A slot of the notification area.
    Slot(usize),
}

/// While the dock has the keyboard.
#[derive(Debug)]
pub(super) struct Keyed {
    stop: Stop,
    /// The window that was in front, which gets the focus back.
    previous: Option<WindowId>,
    /// Where the pointer was. Windows reports it again when something moves under it.
    pointer: Option<PointPx>,
}

impl Dock {
    pub(super) fn run_shortcut(&mut self, window: WindowRef, shortcut: Shortcut) {
        // The Windows key was not pressed alone.
        self.notifications.windows_key_combined();
        if let Shortcut::Layout { forward } = shortcut {
            return self.turn_layout(forward);
        }
        if self.covered || self.is_carrying() || self.is_dragging() {
            return;
        }
        match shortcut {
            Shortcut::App { place, another } => {
                self.close_menu(window, false);
                self.leave_keys(window, false);
                let Some(index) = self.app_at(place) else {
                    return;
                };
                if another {
                    self.open_another(window, Some(index));
                } else {
                    self.open(window, index);
                }
            }
            Shortcut::Focus => match self.keyed.as_ref().map(|keyed| keyed.stop) {
                Some(stop) => self.move_keys(window, self.next_stop(stop, true)),
                None => self.enter_keys(window),
            },
            // Answered above, whatever else goes on.
            Shortcut::Layout { .. } => {}
        }
    }

    /// The item of an app by its place among the apps; the launchpad and the recycle bin have
    /// none.
    fn app_at(&self, place: usize) -> Option<usize> {
        let apps = self.items.iter().enumerate();
        apps.filter(|(_, item)| matches!(item.kind, Kind::Pin(_) | Kind::Running))
            .map(|(index, _)| index)
            .nth(place)
    }

    fn enter_keys(&mut self, window: WindowRef) {
        self.close_menu(window, false);
        self.close_overflow(window);
        self.close_previews(window);
        let previous = apps::foreground();
        self.set_activatable(window, true);
        if !window.activate() {
            self.log
                .warn(format_args!("the dock could not take the focus"));
            return;
        }
        self.keyed = Some(Keyed {
            stop: Stop::Item(0),
            previous,
            pointer: pointer(),
        });
        self.move_keys(window, Stop::Item(0));
    }

    /// Lets go of the keyboard. `refocus` gives it back to the window that had it.
    fn leave_keys(&mut self, window: WindowRef, refocus: bool) -> Option<WindowId> {
        let keyed = self.keyed.take()?;
        self.show_stop(window, None);
        if refocus {
            match keyed.previous {
                Some(previous) if apps::is_user_window(previous) => apps::activate(previous),
                _ => apps::focus_desktop(),
            }
        }
        keyed.previous
    }

    fn stops(&self) -> Vec<Stop> {
        let items = (0..self.items.len()).map(Stop::Item);
        let slots = 0..self.notifications.slot_count();
        items.chain(slots.map(Stop::Slot)).collect()
    }

    /// The stop after or before `stop`, around the ends.
    fn next_stop(&self, stop: Stop, forward: bool) -> Stop {
        let stops = self.stops();
        let count = stops.len();
        // Gone when an app closed: from the start again.
        let Some(at) = stops.iter().position(|&s| s == stop) else {
            return Stop::Item(0);
        };
        stops[if forward { at + 1 } else { at + count - 1 } % count]
    }

    fn move_keys(&mut self, window: WindowRef, stop: Stop) {
        if let Some(keyed) = &mut self.keyed {
            keyed.stop = stop;
            self.show_stop(window, Some(stop));
        }
    }

    /// Shows an icon grown and named, or a part of the area lit and named.
    fn show_stop(&mut self, window: WindowRef, stop: Option<Stop>) {
        let slot = match stop {
            Some(Stop::Slot(slot)) => Some(Hit::Slot(slot)),
            _ => None,
        };
        self.set_hover(window, slot);
        self.tip.over = match stop {
            Some(Stop::Item(index)) => Some(index),
            _ => None,
        };
        let mut rest = Layout::default();
        self.row.layout(&self.geometry.metrics, None, &mut rest);
        self.pointer = self
            .tip
            .over
            .filter(|_| self.magnification)
            .and_then(|index| Some(rest.slots.get(index)?.center));
        self.hover
            .set_target(if self.pointer.is_some() { 1.0 } else { 0.0 });
        self.update_tip(window);
        self.show_tip_now(window);
        // It has the keyboard as long as it is keyed, whatever it is at.
        self.set_activatable(window, stop.is_some());
        self.dirty = true;
    }

    /// Handles an event while the dock has the keyboard. False when the rest should see it.
    pub(super) fn keys_event(&mut self, window: WindowRef, event: &Event) -> bool {
        let Some(keyed) = &self.keyed else {
            return false;
        };
        let stop = keyed.stop;
        match *event {
            Event::PointerMove(_) | Event::PointerLeave if pointer() == keyed.pointer => true,
            // Whichever was used last leads.
            Event::PointerMove(_) | Event::ButtonDown(..) | Event::Deactivated => {
                self.leave_keys(window, false);
                false
            }
            // With the hidden icons open it closes them first.
            Event::Key(VK_ESCAPE) if self.notifications_open() => false,
            Event::Key(VK_ESCAPE) => {
                self.leave_keys(window, true);
                true
            }
            Event::Key(key @ (VK_LEFT | VK_RIGHT)) => {
                self.move_keys(window, self.next_stop(stop, key == VK_RIGHT));
                true
            }
            Event::Key(VK_HOME) => {
                self.move_keys(window, Stop::Item(0));
                true
            }
            Event::Key(VK_END) => {
                if let Some(&last) = self.stops().last() {
                    self.move_keys(window, last);
                }
                true
            }
            Event::Key(VK_RETURN | VK_SPACE) => {
                self.press_stop(window, stop, Button::Left);
                true
            }
            Event::Key(VK_UP | VK_APPS) => {
                self.press_stop(window, stop, Button::Right);
                true
            }
            _ => false,
        }
    }

    /// Does what a click there does.
    fn press_stop(&mut self, window: WindowRef, stop: Stop, button: Button) {
        let hit = match stop {
            // The hidden icons open above, and the keys stay.
            Stop::Slot(slot) if self.part_at(Hit::Slot(slot)) == Some(Part::Arrow) => {
                return self.release_slot(window, slot, button);
            }
            // A layout is changed for the window that had the focus.
            Stop::Slot(slot)
                if self.part_at(Hit::Slot(slot)) == Some(Part::Language)
                    && button == Button::Left =>
            {
                let previous = self.leave_keys(window, true);
                return self.next_language(window, previous);
            }
            Stop::Slot(slot) => slot,
            Stop::Item(index) => {
                let previous = self.leave_keys(window, false);
                match button {
                    Button::Left => self.open(window, index),
                    Button::Right => {
                        self.show_item_menu(window, Some(index), 0.0);
                        self.menu_from_keys(previous);
                    }
                }
                return;
            }
        };
        let previous = self.leave_keys(window, false);
        self.release_slot(window, hit, button);
        self.menu_from_keys(previous);
    }
}
