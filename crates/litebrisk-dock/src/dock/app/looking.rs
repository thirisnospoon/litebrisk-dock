//! Space on a file in Explorer starts a quick look at it (ADR 0030).

use std::time::{Duration, Instant};

use platform::explorer;
use platform::input::{self, KeyUse};
use platform::process::{Child, Job};
use platform::window::WindowRef;

use super::Dock;
use crate::dock::look::LOOK;

/// A Space this soon after a letter belongs to a name being typed to find a file.
const TYPING: Duration = Duration::from_millis(1000);

#[derive(Debug, Default)]
pub(super) struct Looking {
    typed: Option<Instant>,
    /// Space has not been let go since it was pressed.
    held: bool,
    look: Option<(Child, Job)>,
}

impl Dock {
    pub(super) fn look_key(&mut self, key: KeyUse) {
        if !self.settings.quick_look {
            return;
        }
        match key {
            KeyUse::TypingDown => self.looking.typed = Some(Instant::now()),
            KeyUse::OtherUp => self.looking.held = false,
            KeyUse::SpaceDown if !std::mem::replace(&mut self.looking.held, true) => {
                self.look_at_selection();
            }
            _ => {}
        }
    }

    fn look_at_selection(&mut self) {
        let typing = self.looking.typed.is_some_and(|at| at.elapsed() < TYPING);
        // An open look takes the key itself.
        let open = self
            .looking
            .look
            .as_ref()
            .is_some_and(|(look, _)| look.exit_code().is_none());
        if typing || open || input::modifier_held() || explorer::list_in_front().is_none() {
            return;
        }
        let started = Job::new().and_then(|job| Ok((Child::spawn_self(&job, &[LOOK])?, job)));
        match started {
            Ok(look) => self.looking.look = Some(look),
            Err(error) => self.log.warn(format_args!("{error}")),
        }
    }

    pub(super) fn toggle_quick_look(&mut self, window: WindowRef) {
        self.settings.quick_look = !self.settings.quick_look;
        self.looking = Looking::default();
        self.save_settings();
        self.watch_keys(window);
        self.show_panel();
    }
}
