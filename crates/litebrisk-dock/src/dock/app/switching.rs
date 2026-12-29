//! The dock's part in its own Alt+Tab (ADR 0013): when the keys are taken, and which windows
//! there are. The part in turning to another keyboard layout (ADR 0019) is the same.

use domain::switching::Command;
use platform::apps::{self, WindowId};
use platform::input::{self, KeyboardLayout};
use platform::taken_keys::{LayoutChord, Taken, TakenKeys, Wanted};
use platform::window::WindowRef;

use super::Dock;
use crate::dock::layouts::Choice;
use crate::dock::switcher::{Candidate, OPEN_AFTER, Opening};

pub(super) const SWITCH_TIMER: usize = 10;

impl Dock {
    /// Takes Alt+Tab, Win+1 to 9 and Win+T, and the keys that turn to another
    /// keyboard layout, while their settings are on and no program fills the screen.
    pub(super) fn watch_switching(&mut self, window: WindowRef) {
        let layouts = self.settings.layout_panel && self.has_layouts();
        let wanted = Wanted {
            switching: self.settings.alt_tab,
            shortcuts: self.settings.dock_keys,
            layouts,
            layout_chord: layouts.then(LayoutChord::chosen).flatten(),
        };
        if self.covered || self.is_side() || wanted == Wanted::default() {
            self.taken_keys = None;
        } else if self.taken_keys.as_ref().map(TakenKeys::wanted) != Some(wanted) {
            // The old hook goes first, so no key is heard twice.
            self.taken_keys = None;
            match TakenKeys::new(window, wanted) {
                Ok(keys) => self.taken_keys = Some(keys),
                Err(error) => self.log.warn(format_args!("{error}")),
            }
        }
        self.watch_keys(window);
    }

    pub(crate) fn takes_alt_tab(&self) -> bool {
        self.taken_keys
            .as_ref()
            .is_some_and(|keys| keys.wanted().switching)
    }

    /// Runs the shortcuts pressed since the last call and returns what is for the switcher.
    pub(crate) fn take_key_commands(&mut self, window: WindowRef) -> Vec<Command> {
        let Some(keys) = &self.taken_keys else {
            return Vec::new();
        };
        let mut commands = Vec::new();
        for taken in keys.take() {
            match taken {
                Taken::Switch(command) => commands.push(command),
                Taken::Shortcut(shortcut) => self.run_shortcut(window, shortcut),
            }
        }
        commands
    }

    /// The pointer ended the switch: the keys pressed now are not for it.
    pub(crate) fn end_switch(&self) {
        if let Some(keys) = &self.taken_keys {
            keys.end();
        }
    }

    /// Whether the switcher's pictures are due, once for each switch.
    pub(crate) fn take_switch_due(&mut self) -> bool {
        std::mem::take(&mut self.switch_due)
    }

    pub(super) fn switch_is_due(&mut self, window: WindowRef) {
        window.kill_timer(SWITCH_TIMER);
        self.switch_due = true;
    }

    /// Which windows there are to switch between; starts the wait for their pictures.
    pub(crate) fn begin_switch(&mut self, window: WindowRef) -> Option<Opening> {
        let (monitor, _) = self.place()?;
        let front = apps::foreground();
        if let Some(front) = front {
            self.recent.raise(front);
        }
        // The listing may be a moment old.
        let (minimized, open): (Vec<WindowId>, Vec<WindowId>) = self
            .recent
            .iter()
            .filter(|&id| apps::is_user_window(id))
            .partition(|&id| apps::is_minimized(id));
        let windows: Vec<Candidate> = open
            .into_iter()
            .chain(minimized)
            .map(|id| Candidate {
                id,
                icon: self.icon_of(id),
            })
            .collect();
        self.switch_due = false;
        window.set_timer(SWITCH_TIMER, OPEN_AFTER);
        Some(Opening {
            monitor,
            in_front: windows.first().is_some_and(|first| Some(first.id) == front),
            windows,
        })
    }

    fn icon_of(&self, window: WindowId) -> Option<platform::shell::Pixels> {
        let item = self
            .items
            .iter()
            .find(|item| item.windows.contains(&window))?;
        self.icons.get(&item.name)?.clone()
    }

    /// Keeps the order of use up to date with a new listing.
    pub(super) fn note_windows(&mut self) {
        let here: Vec<WindowId> = self
            .running
            .iter()
            .filter(|running| !running.elsewhere)
            .map(|running| running.window)
            .collect();
        self.recent.keep(&here);
        if let Some(front) = apps::foreground() {
            self.recent.raise(front);
        }
    }

    pub(super) fn turn_layout(&mut self, forward: bool) {
        self.layout_turns.push(forward);
    }

    /// The turns to another layout asked for since the last call; `true` for the next one.
    pub(crate) fn take_layout_turns(&mut self) -> Vec<bool> {
        std::mem::take(&mut self.layout_turns)
    }

    /// Which layouts can be turned to now.
    pub(crate) fn layout_choice(&self) -> Option<Choice> {
        let (monitor, _) = self.place()?;
        let layouts = input::installed()
            .inspect_err(|error| self.log.warn(format_args!("{error}")))
            .ok()?;
        Some(Choice {
            monitor,
            layouts,
            current: input::current(),
        })
    }

    /// Has the window in front type with `layout`.
    pub(crate) fn use_layout(&mut self, window: WindowRef, layout: KeyboardLayout) {
        if input::switch_in_front(layout) {
            self.check_language_soon(window);
        } else {
            self.log
                .warn(format_args!("no window in front to switch the layout of"));
        }
    }

    pub(super) fn toggle_layout_panel(&mut self, window: WindowRef) {
        self.settings.layout_panel = !self.settings.layout_panel;
        self.save_settings();
        self.watch_switching(window);
        self.show_panel();
    }

    pub(super) fn toggle_dock_keys(&mut self, window: WindowRef) {
        self.settings.dock_keys = !self.settings.dock_keys;
        self.save_settings();
        self.watch_switching(window);
        self.show_panel();
    }

    pub(super) fn toggle_alt_tab(&mut self, window: WindowRef) {
        self.settings.alt_tab = !self.settings.alt_tab;
        self.save_settings();
        self.watch_switching(window);
        self.show_panel();
    }
}
